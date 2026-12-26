//! The real program opens a run with a swarm and follows its files, on a mock gateway.
use crate::mock_gateway::StandaloneGateway;
use crate::support::{Launch, Terminal};
use crate::swarm_story;
use std::{fs, path::Path, thread, time::Duration};

/// Write the files as the runner of this story had written them when `what` happened.
fn write(folder: &Path, told: &swarm_story::Story, what: &str) {
    fn text(lines: &[impl serde::Serialize]) -> String {
        let lines = lines
            .iter()
            .map(|line| serde_json::to_string(line).unwrap());
        lines.map(|line| line + "\n").collect()
    }
    let moment = told.moment(what);
    let journal = text(&told.journal[..moment.journal]);
    fs::write(folder.join("journal.jsonl"), journal).unwrap();
    fs::write(
        folder.join("board.jsonl"),
        text(&told.board[..moment.board]),
    )
    .unwrap();
}

fn shows(terminal: &mut Terminal, words: &str) {
    assert!(
        terminal.wait_for_text(words, Duration::from_secs(20)),
        "no {words:?} on\n{}",
        terminal.screen_text()
    );
}

#[test]
fn the_view_of_a_swarm_follows_its_files() {
    // The gateway's socket needs a short path, and the folder of the run has to fit in one row.
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let home = temp.path().join("gateway");
    fs::create_dir(&home).unwrap();
    let _gateway = StandaloneGateway::start(&home);
    let mut told = swarm_story::shutdown();
    told.manifest.profile = "fixture".into();
    let runs = temp.path().join("runs");
    let folder = runs.join(told.manifest.run_id.as_str());
    fs::create_dir_all(&folder).unwrap();
    let manifest = serde_json::to_vec(&told.manifest).unwrap();
    fs::write(folder.join("manifest.json"), manifest).unwrap();
    write(&folder, &told, "coordinator #1");
    // The runner holds this lock for as long as it lives.
    let lock = fs::File::create(folder.join("run.lock")).unwrap();
    lock.lock().unwrap();

    let mut terminal = Launch::new(temp.path())
        .hermes_home(&home)
        .answer_queries()
        .size(40, 120)
        .env("TALARIA_RUNS_DIR", &runs.to_string_lossy())
        .args(&["--no-ensure", "--profile", "fixture"])
        .spawn();
    shows(&mut terminal, "Type a message");
    terminal.type_keys(&format!("/workflows {}", folder.display()));
    // An Enter right behind the text would be part of a paste.
    shows(&mut terminal, told.manifest.run_id.as_str());
    thread::sleep(Duration::from_millis(300));
    terminal.type_keys("\r");
    // The coordinator in the middle, and a cell for each member.
    shows(&mut terminal, "0/3 done");
    shows(&mut terminal, "> @heron");
    shows(&mut terminal, "Coordinator");
    assert!(!terminal.screen_text().contains("Round 3"));

    // The run goes on, and the member that a person selected stays selected.
    terminal.type_keys("\x1b[B");
    shows(&mut terminal, "> @kestrel");
    write(&folder, &told, "coordinator #3");
    shows(&mut terminal, "3/5 done");
    shows(&mut terminal, "2 new pieces for");
    shows(&mut terminal, "> @kestrel");

    // A replay starts before the first round and goes on by itself.
    terminal.type_keys("r");
    shows(&mut terminal, "any key stops it");
    shows(&mut terminal, "Start · looking back");
    shows(&mut terminal, "Round 2 · looking back");
    terminal.type_keys("x");
    shows(&mut terminal, "3/5 done");
    shows(&mut terminal, "> @kestrel");

    terminal.type_keys("\t");
    shows(&mut terminal, "> Read what");
    terminal.type_keys("\t");
    shows(&mut terminal, "1 piece, 1 turn · ");
    shows(&mut terminal, "> @kestrel");
    // A line that is written appears on the board, and the selected one stays selected.
    terminal.type_keys("\t");
    shows(&mut terminal, "f Only this member");
    assert!(!terminal.screen_text().contains("Round 4 ──"));
    write(&folder, &told, "coordinator #4");
    shows(&mut terminal, "Round 4 ──");
    terminal.type_keys("f");
    shows(&mut terminal, "only @kestrel");
    terminal.type_keys("\t\t");
    shows(&mut terminal, "> Read what");
    terminal.type_keys("\r");
    shows(&mut terminal, "Assignment");

    write(&folder, &told, "finished");
    drop(lock);
    shows(&mut terminal, "✓ Finished");
    shows(&mut terminal, "11/11 done");
    terminal.type_keys("\x1b");
    shows(&mut terminal, "Branch map");
    // A run that is over can be replayed too.
    terminal.type_keys("\t\t\t");
    shows(&mut terminal, "✓ answered");
    terminal.type_keys("r");
    shows(&mut terminal, "Round 1 · looking back");
    terminal.type_keys(" ");
    shows(&mut terminal, "✓ answered");
    terminal.type_keys("\x1b");
    shows(&mut terminal, "Type a message");
}
