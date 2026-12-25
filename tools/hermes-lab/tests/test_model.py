"""The scripted model: its rules, and what goes over the wire."""

import json
import tempfile
import threading
import unittest
import urllib.error
import urllib.request
from pathlib import Path

import model


def user(text):
    return {"role": "user", "content": text}


def said(text):
    return {"role": "assistant", "content": text}


def tool(text):
    return {"role": "tool", "content": text}


TERMINAL = {"type": "function", "function": {"name": "terminal"}}


class Rules(unittest.TestCase):
    def text(self, *messages):
        return "".join(model.script(list(messages)).chunks)

    def command(self, *messages):
        (only,) = model.script(list(messages)).calls
        return only["name"], only["arguments"]

    def test_answers_are_worked_out_from_the_prompt(self):
        self.assertEqual(self.text(user("What is 1234 plus 4321? Reply with only the number.")), "5555")
        self.assertEqual(self.text(user("join these two words with a hyphen and reply with only the result: pine and 4821")), "pine-4821")
        self.assertEqual(self.text(user("Reply with the single word ok.")), "ok")

    def test_a_title_request_is_not_taken_for_the_prompt_it_quotes(self):
        system = {"role": "system", "content": "You name chat sessions. Given the user's opening message, write a title"}
        self.assertEqual(self.text(system, user("What is 1 plus 1?")), model.TITLE)

    def test_a_commit_message_request_is_known(self):
        self.assertEqual(model.script([user("Diff to describe:\n+a")]).rule, "commit-message")

    def test_a_recall_needs_the_history(self):
        ask = user("What number did you give me before? Reply with only the number.")
        self.assertEqual(self.text(user("What is 2 plus 3?"), said("5"), ask), "5")
        self.assertEqual(self.text(ask), "I gave no number.")

    def test_a_count_is_paced_and_ends_with_the_asked_line(self):
        reply = model.script([user("Write the integers from 1 to 3, then the string formed by placing 77 immediately before 31.")])
        self.assertEqual("".join(reply.chunks), "1\n2\n3\n7731")
        self.assertGreater(reply.pace, 0)

    def test_a_command_is_run_once_and_its_result_reported(self):
        ask = user("Run this exact shell command and then tell me its exit code: rm -rf .pytest_cache")
        self.assertEqual(self.command(ask), ("terminal", {"command": "rm -rf .pytest_cache"}))
        self.assertIn("BLOCKED", self.text(ask, tool("BLOCKED by policy")))

    def test_a_repeated_command_runs_the_asked_number_of_times(self):
        ask = user("Run the shell command sleep 3 two times, then reply with the single word finished.")
        self.assertEqual(self.command(ask, tool("")), ("terminal", {"command": "sleep 3"}))
        self.assertEqual(self.text(ask, tool(""), tool("")), "finished")

    def test_delegation_reports_a_pause_only_when_the_tool_did(self):
        ask = user("Call the delegate_task tool once to start one subagent whose goal is to read notes.txt.")
        name, arguments = self.command(ask)
        self.assertEqual((name, len(arguments["tasks"])), ("delegate_task", 1))
        self.assertIn("paused", self.text(ask, tool("Delegation spawning is paused")))
        self.assertEqual(self.text(ask, tool("{}")), "done")

    def test_a_command_before_a_join_runs_first(self):
        ask = user("Run the shell command ls /none, then join these two words with a hyphen and reply with only the result: oak and 7")
        self.assertEqual(self.command(ask), ("terminal", {"command": "ls /none"}))
        self.assertEqual(self.text(ask, tool("no such file")), "oak-7")

    def test_an_edit_uses_the_file_tool(self):
        ask = user("In notes.txt change the word beta to gamma. Use your file editing tool, then join these two words "
                   "with a hyphen and reply with only the result: oak and 7")
        name, arguments = self.command(ask)
        self.assertEqual((name, arguments["old_string"], arguments["new_string"]), ("patch", "beta", "gamma"))
        self.assertEqual(self.text(ask, tool("ok")), "oak-7")

    def test_a_mention_and_a_marker_are_read_from_what_arrived(self):
        self.assertIn("average", self.text(user("Summarize @file:calc.py in one sentence\ndef average(values): ...")))
        self.assertIn("not given", self.text(user("Summarize @file:calc.py in one sentence")))
        self.assertEqual(self.text(user("line 87 the marker is oak-7\nWhat is the marker on line 87?")), "oak-7")
        self.assertEqual(model.script([user("What is the marker on line 87?")]).rule, "unscripted")

    def test_a_plan_ticks_every_item(self):
        ask = user("Use your todo_list tool to write a plan with exactly three items: ...")
        steps = model.plan_steps()
        self.assertEqual(steps[-1]["arguments"]["todos"][-1]["status"], "completed")
        self.assertEqual([step["arguments"]["command"] for step in steps if step["name"] == "terminal"],
                         ["touch a.txt", "sleep 30", "touch b.txt"])
        self.assertEqual(self.text(ask, *[tool("ok")] * len(steps)), "done")

    def test_an_unknown_prompt_is_never_answered_as_if_it_were_known(self):
        self.assertEqual(model.script([user("Sing.")]).rule, "unscripted")
        self.assertEqual(model.script([]).rule, "unscripted")


class Wire(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.log = Path(folder.name) / "model.jsonl"
        self.server = model.ModelServer(self.log, clock=lambda: 7.0)
        threading.Thread(target=self.server.serve_forever, kwargs={"poll_interval": 0.01}, daemon=True).start()
        self.addCleanup(self.server.close)

    def post(self, path, body):
        request = urllib.request.Request(self.server.base_url + path, json.dumps(body).encode(), {"Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=10) as answer:
            return answer.read().decode()

    def test_a_stream_ends_with_usage_and_done(self):
        body = self.post("/chat/completions", {"stream": True, "messages": [user("What is 1 plus 1?")]})
        rows = [line[6:] for line in body.splitlines() if line.startswith("data: ")]
        self.assertEqual(rows[-1], "[DONE]")
        self.assertGreater(json.loads(rows[-2])["usage"]["total_tokens"], 0)
        text = "".join(choice["delta"].get("content") or "" for row in rows[:-1] for choice in json.loads(row)["choices"])
        self.assertEqual(text, "2")

    def test_a_tool_that_was_not_offered_is_said_and_logged(self):
        ask = [user("Run this exact shell command: ls")]
        offered = json.loads(self.post("/chat/completions", {"messages": ask, "tools": [TERMINAL]}))
        self.assertEqual(offered["choices"][0]["finish_reason"], "tool_calls")
        self.assertEqual(model.unscripted(self.log), [])
        refused = json.loads(self.post("/chat/completions", {"messages": ask}))
        self.assertIn("did not offer the tool terminal", refused["choices"][0]["message"]["content"])
        self.assertEqual([row["rule"] for row in model.unscripted(self.log)], ["tool-not-offered"])

    def test_a_tool_behind_tool_call_is_reached_through_it(self):
        ask = [user("Run this exact shell command: ls")]
        gate = {"type": "function", "function": {"name": "tool_call"}}
        (only,) = json.loads(self.post("/chat/completions", {"messages": ask, "tools": [gate]}))["choices"][0]["message"]["tool_calls"]
        self.assertEqual(only["function"]["name"], "tool_call")
        self.assertEqual(json.loads(only["function"]["arguments"]), {"name": "terminal", "arguments": {"command": "ls"}})

    def test_the_model_list_names_the_context_window(self):
        with urllib.request.urlopen(self.server.base_url + "/models", timeout=10) as answer:
            (row,) = json.load(answer)["data"]
        self.assertEqual((row["id"], row["context_length"]), (model.MODEL, model.CONTEXT_LENGTH))

    def test_another_api_is_refused(self):
        with self.assertRaises(urllib.error.HTTPError) as caught:
            self.post("/responses", {})
        caught.exception.close()
        self.assertEqual(caught.exception.code, 404)


if __name__ == "__main__":
    unittest.main()
