//! Store tests, against an in-memory database.

use super::*;
use crate::terminal::styled::{CellStyle, Col};

fn block(command: &str) -> Block {
    let mut line = StyledLine::default();
    line.push(
        'x',
        CellStyle {
            fg: Some(Col::Ansi(2)),
            ..Default::default()
        },
    );
    Block {
        id: None,
        command: command.into(),
        output: vec![line],
        cwd: "/tmp".into(),
        git_branch: Some("main".into()),
        exit_code: Some(1),
        started_at: 10,
        finished_at: Some(20),
        truncated: false,
        output_dropped: false,
    }
}

#[test]
fn saves_updates_and_restores_blocks() {
    let store = Store::in_memory().unwrap();
    store.create_session("s1", "/tmp", 1).unwrap();
    let mut b = block("ls");
    let id = store.save_block("s1", &b).unwrap();
    b.id = Some(id);
    b.exit_code = Some(0);
    store.save_block("s1", &b).unwrap();
    let back = store.blocks("s1").unwrap();
    assert_eq!(back, vec![b]);
}

#[test]
fn finished_blocks_feed_history_newest_first_and_filters_apply() {
    let store = Store::in_memory().unwrap();
    store.create_session("s1", "/tmp", 1).unwrap();
    for (i, cmd) in ["ls", "git status", "ls"].iter().enumerate() {
        let mut b = block(cmd);
        b.started_at = i as i64 * 100;
        b.id = Some(store.save_block("s1", &b).unwrap());
        store.add_history("s1", &b).unwrap();
    }
    let all = store.history(&HistoryFilter::All, 10).unwrap();
    let commands: Vec<&str> = all.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(commands, vec!["ls", "git status"]);
    assert_eq!(all[0].at, 200);
    assert!(
        store
            .history(&HistoryFilter::Directory("/other".into()), 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .history(&HistoryFilter::Below("/tmp".into()), 10)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn imports_zsh_history_once() {
    let store = Store::in_memory().unwrap();
    let file = std::env::temp_dir().join(format!("blockterm-zsh-{}", std::process::id()));
    std::fs::write(
        &file,
        ": 1700000000:0;ls -la\n: 1700000005:2;echo a\\\nb\nplain\n",
    )
    .unwrap();
    assert_eq!(store.import_zsh(&file).unwrap(), 3);
    assert_eq!(store.import_zsh(&file).unwrap(), 0);
    let commands: Vec<String> = store
        .history(&HistoryFilter::All, 10)
        .unwrap()
        .into_iter()
        .map(|e| e.command)
        .collect();
    assert!(commands.contains(&"echo a\nb".to_string()));
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn size_limit_drops_old_large_outputs_first_and_spares_the_open_session() {
    let store = Store::in_memory().unwrap();
    store.create_session("old", "/", 0).unwrap();
    store.create_session("open", "/", 0).unwrap();
    let day = 24 * 3600 * 1000;
    let now = 30 * day;
    let save = |session: &str, at: i64, lines: usize| {
        let mut b = block("cmd");
        b.started_at = at;
        b.output = vec![b.output[0].clone(); lines];
        store.save_block(session, &b).unwrap()
    };
    let old_small = save("old", day, 10);
    let old_big = save("old", 2 * day, 5000);
    let recent = save("old", now - day, 5000);
    save("open", day, 5000);
    let dropped = store
        .enforce_limit(0, store.size().unwrap() - 1, "open", now)
        .unwrap();
    assert_eq!(dropped, 1, "one big old output frees enough");
    let flags: Vec<(i64, bool)> = store
        .blocks("old")
        .unwrap()
        .iter()
        .map(|b| (b.id.unwrap(), b.output_dropped))
        .collect();
    assert_eq!(
        flags,
        vec![(old_small, false), (old_big, true), (recent, false)]
    );
    assert!(
        store
            .blocks("open")
            .unwrap()
            .iter()
            .all(|b| !b.output_dropped)
    );
}

#[test]
fn closed_sessions_are_not_restorable() {
    let store = Store::in_memory().unwrap();
    store.create_session("a", "/a", 1).unwrap();
    store.create_session("b", "/b", 2).unwrap();
    store.close_session("b", 3).unwrap();
    let ids: Vec<String> = store
        .restorable_sessions()
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids, vec!["a"]);
}
