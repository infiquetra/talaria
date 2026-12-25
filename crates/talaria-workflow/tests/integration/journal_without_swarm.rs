#![cfg(feature = "fake-gateway")]
use crate::support::harness::*;
use talaria_workflow::journal::{
    Record,
    fake_gateway::{FakeGateway, FakeOutcome},
};

const SCRIPT: &str = "
phase('Find');
const first = await agent('look at the tree', {label:'first', tier:'cheap', isolation:'worktree', toolsets:['file']});
const lost = await agent('look somewhere else', {label:'lost', effort:'high'});
log('first said ' + first + ', lost said ' + lost);
phase('Check');
const last = await agent('check ' + first, {label:'last', schema:{properties:{ok:{type:'boolean'}},required:['ok'],type:'object'}});
return {first, lost, last};";

/// The journal with everything that differs from run to run replaced: the run id, the times and
/// the session ids, which the fake gateway makes from the run id.
fn normalised(harness: &Harness) -> String {
    let mut text = std::fs::read_to_string(records_path(&harness.dir)).unwrap();
    for (number, line) in harness.records().iter().enumerate() {
        if let Record::SessionBound { session_id, .. } = &line.record {
            text = text.replace(session_id, &format!("session-{number}"));
        }
    }
    text.replace(harness.dir.run_id().as_str(), "RUN")
        .lines()
        .map(|line| {
            let (before, after) = line.split_once("\"at_ms\":").unwrap();
            let end = after.find(|c: char| !c.is_ascii_digit()).unwrap();
            format!("{before}\"at_ms\":0{}\n", &after[end..])
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_script_without_a_swarm_writes_the_same_journal() {
    let script = source(SCRIPT);
    let mut harness = Harness::new(&script);
    let mut lost = rule("lost", "", 10, None);
    lost.outcome = FakeOutcome::Failed;
    harness.gateway = FakeGateway::new().with_script(vec![
        rule("first", "a tree", 10, None),
        lost,
        rule("last", r#"{"ok":true}"#, 10, None),
    ]);
    // The first execution dies after two agents, so the resume line, a replayed agent and a
    // failed one that runs again are part of the comparison.
    harness.crash_after_finished(&script, 2).await;
    result(harness.run(&script).await.outcome);
    let written = normalised(&harness);
    if let Some(path) = std::env::var_os("TALARIA_WRITE_JOURNAL_GOLDEN") {
        std::fs::write(path, &written).unwrap();
    }
    similar_lines(
        &written,
        include_str!("../journal_golden/without_swarm.jsonl"),
    );
}

fn similar_lines(written: &str, golden: &str) {
    for (index, (written, golden)) in written.lines().zip(golden.lines()).enumerate() {
        assert_eq!(written, golden, "journal line {}", index + 1);
    }
    assert_eq!(written.lines().count(), golden.lines().count());
}
