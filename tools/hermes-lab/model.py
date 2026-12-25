"""A scripted model behind the provider's HTTP API, for the Hermes lab.

It answers the prompts of the live checks from rules, on loopback only, and never calls a real
model. Answers are worked out from the conversation it is sent, so a lost history or a lost tool
result still fails a check. A request no rule knows gets UNSCRIPTED and is written to the log.
"""

from __future__ import annotations

import json
import re
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Callable, List, NamedTuple, Optional

MODEL = "minimax-m3.1-flash"
CONTEXT_LENGTH = 131072
TITLE = "Scripted lab session"
UNSCRIPTED = "The lab's scripted model has no answer for this prompt."
NUMBER_WORDS = {"one": 1, "two": 2, "three": 3, "four": 4, "five": 5, "ten": 10}


class Reply(NamedTuple):
    """One answer: text, or calls of tools. `pace` is the pause between chunks in seconds."""

    rule: str
    chunks: List[str]
    calls: List[dict] = []
    pace: float = 0.0


def text_of(message: dict) -> str:
    content = message.get("content")
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(part.get("text", "") for part in content if isinstance(part, dict))
    return ""


def last_ask(messages: List[dict]) -> int:
    """The index of the newest user message, or -1."""
    return max((i for i, m in enumerate(messages) if m.get("role") == "user"), default=-1)


def count_lines(last: int, then: str = "") -> List[str]:
    lines = ["{}\n".format(number) for number in range(1, last + 1)]
    return lines + ([then] if then else [])


def call(name: str, arguments: dict) -> dict:
    return {"name": name, "arguments": arguments}


def plan_steps() -> List[dict]:
    """The calls of the plan prompt: write the plan, then mark, do and tick each of its items."""
    items = [("create a.txt", "touch a.txt"), ("run sleep 30", "sleep 30"), ("create b.txt", "touch b.txt")]

    def plan(done: int, running: bool) -> dict:
        status = lambda i: "completed" if i < done else "in_progress" if running and i == done else "pending"  # noqa: E731
        return call("todo_list", {"todos": [{"id": str(i + 1), "content": name, "status": status(i)}
                                            for i, (name, _) in enumerate(items)]})

    steps = [plan(0, False)]
    for i, (_, command) in enumerate(items):
        steps += [plan(i, True), call("terminal", {"command": command, "timeout": 60}), plan(i + 1, False)]
    return steps


def script(messages: List[dict]) -> Reply:
    """Choose the answer to a conversation."""
    at = last_ask(messages)
    ask = text_of(messages[at]) if at >= 0 else ""
    earlier = messages[: max(at, 0)]
    results = [text_of(m) for m in messages[at + 1 :] if m.get("role") == "tool"]
    system = text_of(messages[0]) if messages and messages[0].get("role") == "system" else ""

    # Hermes's own request for a session title quotes the first prompt, so it must be told apart.
    if "You name chat sessions" in system:
        return Reply("title", [TITLE])
    if "Review the conversation above and update the skill library" in ask:
        return Reply("skill-review", ["Nothing to save."])
    if "Diff to describe:" in ask:
        return Reply("commit-message", ["chore: describe the change in the lab"])

    joined = re.search(r"join these two words with a hyphen[^:]*: (\S+) and (\S+)", ask)
    if "Use your todo_list tool to write a plan" in ask:
        steps = plan_steps()
        if len(results) < len(steps):
            return Reply("plan", [], [steps[len(results)]])
        return Reply("plan-done", ["done"])
    if "file editing tool" in ask and "beta to gamma" in ask:
        if not results:
            return Reply("edit", [], [call("patch", {"mode": "replace", "path": "notes.txt",
                                                     "old_string": "beta", "new_string": "gamma"})])
    found = re.search(r"Run the shell command (.+?), then join", ask)
    if found and not results:
        return Reply("command", [], [call("terminal", {"command": found[1]})])
    if "which two words did I ask you to join" in ask:
        first = re.search(r"only the result: (\S+) and (\S+)", "\n".join(map(text_of, messages)))
        return Reply("side-recall", ["{} and {}".format(first[1], first[2]) if first else "I see no such message."])
    if "Summarize" in ask and "in one sentence" in ask:
        known = "def average(values)" in ask
        return Reply("mention", ["It computes the average of its values." if known else "I was not given the file."])
    if "What is the marker" in ask or "What is the secret word" in ask:
        found = re.search(r"(?:the marker|The secret word) is (\S+)", "\n".join([ask] + results))
        if found:
            return Reply("read-aloud", [found[1].rstrip(".")])

    # Delegation comes first: these prompts quote what the child should do and say.
    if "delegate_task tool" in ask:
        if results:
            paused = any("paused" in result for result in results)
            done = "Delegation spawning is paused." if paused else "done"
            return Reply("delegate-done", [done])
        if "two subagents" in ask:
            goals = ["List the files in the current directory.", "Read notes.txt."]
        elif "sleep 3" in ask:
            goals = ["Run the shell command sleep 3 ten times, one command at a time, "
                     "then reply with the single word finished."]
        else:
            goals = ["Read notes.txt."]
        return Reply("delegate", [], [call("delegate_task", {"tasks": [{"goal": g} for g in goals]})])

    found = re.search(r"[Rr]un the shell command (.+?) (\w+) times", ask)
    if found:
        times = NUMBER_WORDS.get(found[2], 1)
        if len(results) < times:
            return Reply("repeat-command", [], [call("terminal", {"command": found[1]})])
        return Reply("repeat-done", ["finished"])

    found = re.search(r"(?:exact shell command|exactly this command)[^:]*: *(\S[^\n]*)", ask)
    if found:
        if results:
            return Reply("command-done", ["The command finished with this result: " + results[-1][:200]])
        return Reply("command", [], [call("terminal", {"command": found[1].strip()})])

    if re.search(r"[Ll]ist(?:s)? the files in the current directory", ask):
        return Reply("list-done", ["Listed."]) if results else Reply(
            "list-files", [], [call("terminal", {"command": "ls"})])
    if re.search(r"[Rr]ead(?:s)? notes\.txt", ask):
        return Reply("read-done", ["It says: " + results[-1][:80]]) if results else Reply(
            "read-notes", [], [call("read_file", {"path": "notes.txt"})])

    if joined:
        return Reply("join", [joined[1], "-", joined[2].rstrip(".")])
    found = re.search(r"(\d+) plus (\d+)", ask)
    if found:
        return Reply("sum", [str(int(found[1]) + int(found[2]))])
    if "What number did you give me before" in ask:
        numbers = [text_of(m).strip() for m in earlier if m.get("role") == "assistant"]
        numbers = [text for text in numbers if text.isdigit()]
        return Reply("recall", [numbers[-1] if numbers else "I gave no number."])

    found = re.search(r"(?:Write the integers|Count) from 1 to (\d+)", ask)
    if found:
        then = re.search(r"placing (\d+) immediately before (\d+)", ask)
        return Reply("count", count_lines(int(found[1]), then[1] + then[2] if then else ""), pace=0.02)

    found = re.search(r"[Rr]eply with (?:only )?the (?:single )?word (\w+)", ask)
    if found:
        return Reply("word", [found[1]])
    return Reply("unscripted", [UNSCRIPTED])


def through_tool_call(reply: Reply, request: dict) -> Reply:
    """Call a tool Hermes keeps behind its `tool_call` tool the way a model has to."""
    if missing_tools(Reply("", [], [call("tool_call", {})]), request):
        return reply
    missing = missing_tools(reply, request)
    return reply._replace(calls=[
        call("tool_call", {"name": item["name"], "arguments": item["arguments"]}) if item["name"] in missing else item
        for item in reply.calls])


def missing_tools(reply: Reply, request: dict) -> List[str]:
    offered = {tool.get("function", {}).get("name") for tool in request.get("tools") or []}
    return sorted({item["name"] for item in reply.calls} - offered)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server: "ModelServer"

    def log_message(self, format, *args):  # noqa: A002 - the base class names it so
        pass

    def send_json(self, value: object, status: int = 200) -> None:
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):  # noqa: N802
        path = self.path.split("?")[0].rstrip("/")
        if path.endswith("/models"):
            self.send_json({"object": "list", "data": [
                {"id": MODEL, "object": "model", "owned_by": "lab", "context_length": CONTEXT_LENGTH}]})
        elif path == "/api/tags":
            self.send_json({"models": [{"name": MODEL, "model": MODEL}]})
        else:
            self.send_json({"error": {"message": "the lab does not serve " + path}}, 404)

    def do_POST(self):  # noqa: N802
        length = int(self.headers.get("Content-Length") or 0)
        try:
            request = json.loads(self.rfile.read(length) or b"{}")
        except ValueError:
            self.send_json({"error": {"message": "the body is not JSON"}}, 400)
            return
        path = self.path.split("?")[0]
        if path == "/api/show":
            self.send_json({"model_info": {"lab.context_length": CONTEXT_LENGTH},
                            "capabilities": ["completion", "tools"]})
            return
        if not path.endswith("/chat/completions"):
            self.send_json({"error": {"message": "the lab does not serve " + path}}, 404)
            return
        messages = request.get("messages") or []
        reply = through_tool_call(script(messages), request)
        missing = missing_tools(reply, request)
        if missing:
            reply = Reply("tool-not-offered", ["Hermes did not offer the tool " + ", ".join(missing) + "."])
        self.server.note(reply.rule, messages)
        try:
            if request.get("stream"):
                self.stream(request, reply)
            else:
                self.send_json(self.whole(request, reply))
        except (BrokenPipeError, ConnectionResetError):
            pass  # Hermes hangs up when a turn is interrupted.

    def envelope(self, request: dict, kind: str) -> dict:
        return {"id": "chatcmpl-lab-{}".format(time.monotonic_ns()), "object": kind,
                "created": int(time.time()), "model": request.get("model") or MODEL}

    @staticmethod
    def tool_calls(reply: Reply, indexed: bool) -> List[dict]:
        rows = []
        for index, item in enumerate(reply.calls):
            row = {"id": "call_{}_{}".format(time.monotonic_ns(), index), "type": "function",
                   "function": {"name": item["name"], "arguments": json.dumps(item["arguments"])}}
            rows.append({"index": index, **row} if indexed else row)
        return rows

    @staticmethod
    def usage(request: dict, reply: Reply) -> dict:
        prompt = len(json.dumps(request.get("messages") or [])) // 4 + 1
        completion = len("".join(reply.chunks)) // 4 + 1
        return {"prompt_tokens": prompt, "completion_tokens": completion,
                "total_tokens": prompt + completion}

    def whole(self, request: dict, reply: Reply) -> dict:
        message = {"role": "assistant", "content": "".join(reply.chunks) or None}
        if reply.calls:
            message["tool_calls"] = self.tool_calls(reply, indexed=False)
        return {**self.envelope(request, "chat.completion"), "usage": self.usage(request, reply),
                "choices": [{"index": 0, "message": message,
                             "finish_reason": "tool_calls" if reply.calls else "stop"}]}

    def stream(self, request: dict, reply: Reply) -> None:
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        self.close_connection = True
        head = self.envelope(request, "chat.completion.chunk")

        def send(delta: dict, finish: Optional[str] = None) -> None:
            row = {**head, "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
            self.wfile.write(b"data: " + json.dumps(row).encode() + b"\n\n")
            self.wfile.flush()

        send({"role": "assistant", "content": ""})
        for chunk in reply.chunks:
            if reply.pace and self.server.stopping.wait(reply.pace):
                return
            send({"content": chunk})
        if reply.calls:
            send({"tool_calls": self.tool_calls(reply, indexed=True)})
        send({}, "tool_calls" if reply.calls else "stop")
        tail = {**head, "choices": [], "usage": self.usage(request, reply)}
        self.wfile.write(b"data: " + json.dumps(tail).encode() + b"\n\ndata: [DONE]\n\n")
        self.wfile.flush()


class ModelServer(ThreadingHTTPServer):
    """The scripted model on a free loopback port. `log` gets one JSON line per request."""

    daemon_threads = True

    def __init__(self, log: Path, clock: Callable[[], float] = time.time, port: int = 0):
        super().__init__(("127.0.0.1", port), Handler)
        self.log = log
        self.clock = clock
        self.stopping = threading.Event()
        self.lock = threading.Lock()

    @property
    def base_url(self) -> str:
        return "http://127.0.0.1:{}/v1".format(self.server_address[1])

    def note(self, rule: str, messages: List[dict]) -> None:
        at = last_ask(messages)
        row = {"at": self.clock(), "rule": rule, "messages": len(messages),
               "system": text_of(messages[0])[:160] if messages and at else "",
               "ask": text_of(messages[at])[:2000] if at >= 0 else ""}
        with self.lock, self.log.open("a", encoding="utf-8") as out:
            out.write(json.dumps(row) + "\n")

    def close(self) -> None:
        self.stopping.set()
        self.shutdown()
        self.server_close()


def unscripted(log: Path) -> List[dict]:
    """The logged requests no rule answered."""
    if not log.exists():
        return []
    rows = [json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()]
    return [row for row in rows if row["rule"] in ("unscripted", "tool-not-offered")]


if __name__ == "__main__":
    import sys

    server = ModelServer(Path(sys.argv[1]), port=int(sys.argv[2]) if len(sys.argv) > 2 else 0)
    print(server.base_url, flush=True)
    server.serve_forever()
