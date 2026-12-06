//! Sizes a session's row of runners in Herdr by writing split weights straight into the core's
//! layout document (`herdr-app`, read with `doc.get` and written with `doc.set` through
//! `hc connect`). The session keeps 3/4 of the space it shares with its runners, the row gets
//! 1/4, and the runners in the row share it equally.
//!
//! This is what Herdr itself does after a drag or `pane.resize`: it turns pixels into weights
//! and writes them to this document. Writing the weights directly needs no measuring. It is not
//! an official Herdr interface, so when the document doesn't look as expected nothing is changed.
//!
//! [`place`] also adds a runner's pane to the row in the same write, so it appears at its final
//! size at once (Herdr shows a pane a document gives it, as for another screen's change), and
//! [`remove`] takes one out the same way: the runner keeps running, without a pane, as if parked.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

/// Share of the session's space the runner row gets.
const ROW_SHARE: f64 = 0.25;
/// A new pane can take a moment to appear in the document, and the app may write it at the same
/// time (then our write is refused and tried again). Checked often, so the size is set as soon
/// as the pane is there (one check is a few milliseconds); up to about three seconds.
const ATTEMPTS: usize = 300;
const RETRY: Duration = Duration::from_millis(10);
/// Herdr writes the document in more than one step when it places a pane: we write only once
/// the version has stayed the same this long, or our write lands between its steps (Herdr then
/// shows "Layout changed elsewhere" and its next step undoes the sizes).
const QUIET: Duration = Duration::from_millis(60);

/// Gives the runner row below `session` a quarter of their space and equal widths. False when the
/// layout isn't a session with its runners below it (then it is left alone).
pub fn arrange(session: &str, runners: &[String]) -> Result<bool> {
    let mut seen: Option<(u64, std::time::Instant)> = None;
    for _ in 0..ATTEMPTS {
        let got = rpc("doc.get", json!({ "name": "herdr-app" }))?;
        let version = got["version"].as_u64().context("no document version")?;
        let mut doc = got["value"].clone();
        if !arrange_tree(&mut doc, session, runners) {
            std::thread::sleep(RETRY);
            continue;
        }
        // Wait until Herdr has stopped writing (the same version for QUIET).
        match seen {
            Some((v, since)) if v == version && since.elapsed() >= QUIET => {}
            Some((v, _)) if v == version => {
                std::thread::sleep(RETRY);
                continue;
            }
            _ => {
                seen = Some((version, std::time::Instant::now()));
                std::thread::sleep(RETRY);
                continue;
            }
        }
        let set = rpc_raw(
            "doc.set",
            json!({ "name": "herdr-app", "value": doc, "version": version }),
        )?;
        if set.get("result").is_some() {
            return Ok(true);
        }
        std::thread::sleep(RETRY);
    }
    Ok(false)
}

/// Gives `runner` a pane in the session's row (making the row below the session if there is
/// none) and sizes the row, all in one write. False if the session isn't in the document.
pub fn place(session: &str, runner: &str, runners: &[String]) -> Result<bool> {
    for _ in 0..ATTEMPTS {
        let got = rpc("doc.get", json!({ "name": "herdr-app" }))?;
        let version = got["version"].as_u64().context("no document version")?;
        let mut doc = got["value"].clone();
        if !place_tree(&mut doc, session, runner, runners) {
            return Ok(false);
        }
        let set = rpc_raw(
            "doc.set",
            json!({ "name": "herdr-app", "value": doc, "version": version }),
        )?;
        if set.get("result").is_some() {
            return Ok(true);
        }
        // Herdr wrote in between: read again.
        std::thread::sleep(RETRY);
    }
    Ok(false)
}

pub(crate) fn place_tree(doc: &mut Value, session: &str, runner: &str, runners: &[String]) -> bool {
    let Some(spaces) = doc["spaces"].as_array_mut() else {
        return false;
    };
    let mut all: Vec<String> = runners.to_vec();
    if !all.iter().any(|r| r == runner) {
        all.push(runner.to_string());
    }
    for space in spaces {
        let Some(tabs) = space["tabs"].as_array_mut() else {
            continue;
        };
        for tab in tabs {
            if place_node(&mut tab["root"], session, runner, &all) {
                return true;
            }
        }
    }
    false
}

/// Finds the session's block and puts the runner below it: into its runner row, or into a new
/// column made of the session and the runner (which keeps the session's place and size).
fn place_node(node: &mut Value, session: &str, runner: &str, runners: &[String]) -> bool {
    let is_column = node.get("type").and_then(Value::as_str) == Some("column");
    let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) else {
        return false;
    };
    let Some(at) = children
        .iter()
        .position(|c| terminal_of(c) == Some(session))
    else {
        return children
            .iter_mut()
            .any(|child| place_node(child, session, runner, runners));
    };
    let new_block =
        json!({ "type": "block", "id": new_id('p'), "content": { "terminal": runner } });
    let has_row = is_column
        && at + 1 < children.len()
        && runner_blocks(&children[at + 1], runners, &mut Vec::new());
    if has_row {
        let area = &mut children[at + 1];
        if area.get("type").and_then(Value::as_str) == Some("row") {
            if let Some(kids) = area["children"].as_array_mut() {
                kids.push(new_block);
            }
        } else {
            let size = area.get("size").cloned();
            let mut first = area.take();
            if let Some(obj) = first.as_object_mut() {
                obj.remove("size");
            }
            *area = json!({ "type": "row", "id": new_id('s'), "children": [first, new_block] });
            if let Some(size) = size {
                area["size"] = size;
            }
        }
    } else {
        let size = children[at].get("size").cloned();
        let mut session_block = children[at].take();
        if let Some(obj) = session_block.as_object_mut() {
            obj.remove("size");
        }
        let mut column =
            json!({ "type": "column", "id": new_id('s'), "children": [session_block, new_block] });
        if let Some(size) = size {
            column["size"] = size;
        }
        children[at] = column;
    }
    // Then the same sizes as `arrange` gives them.
    arrange_node(node, session, runners)
}

/// Takes `runner`'s pane out of the session's row and sizes the rest, in one write; the last one
/// takes the row away and the session gets its whole space back. False if it has no pane there.
pub fn remove(session: &str, runner: &str, runners: &[String]) -> Result<bool> {
    for _ in 0..ATTEMPTS {
        let got = rpc("doc.get", json!({ "name": "herdr-app" }))?;
        let version = got["version"].as_u64().context("no document version")?;
        let mut doc = got["value"].clone();
        if !remove_tree(&mut doc, session, runner, runners) {
            return Ok(false);
        }
        let set = rpc_raw(
            "doc.set",
            json!({ "name": "herdr-app", "value": doc, "version": version }),
        )?;
        if set.get("result").is_some() {
            return Ok(true);
        }
        std::thread::sleep(RETRY);
    }
    Ok(false)
}

pub(crate) fn remove_tree(
    doc: &mut Value,
    session: &str,
    runner: &str,
    runners: &[String],
) -> bool {
    let Some(spaces) = doc["spaces"].as_array_mut() else {
        return false;
    };
    for space in spaces {
        let Some(tabs) = space["tabs"].as_array_mut() else {
            continue;
        };
        for tab in tabs {
            if remove_node(&mut tab["root"], session, runner, runners) {
                return true;
            }
        }
    }
    false
}

/// Finds the column with the session above its runner area and takes the runner out of it.
fn remove_node(node: &mut Value, session: &str, runner: &str, runners: &[String]) -> bool {
    let is_column = node.get("type").and_then(Value::as_str) == Some("column");
    let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) else {
        return false;
    };
    let at = children
        .iter()
        .position(|c| terminal_of(c) == Some(session));
    let ours = matches!(at, Some(at) if is_column
        && at + 1 < children.len()
        && runner_blocks(&children[at + 1], runners, &mut Vec::new()));
    if !ours {
        return children
            .iter_mut()
            .any(|child| remove_node(child, session, runner, runners));
    }
    let at = at.unwrap_or_default();
    let mut blocks = Vec::new();
    runner_blocks(&children[at + 1], runners, &mut blocks);
    let before = blocks.len();
    blocks.retain(|b| terminal_of(b) != Some(runner));
    if blocks.len() == before {
        return false;
    }
    if blocks.is_empty() {
        // No runners left: the row goes, and a column of just the session becomes the session.
        children.remove(at + 1);
        if children.len() == 1 {
            let size = node.get("size").cloned();
            let mut session_block = node["children"][0].take();
            match size {
                Some(size) => session_block["size"] = size,
                None => {
                    if let Some(obj) = session_block.as_object_mut() {
                        obj.remove("size");
                    }
                }
            }
            *node = session_block;
        }
        return true;
    }
    let area = &mut children[at + 1];
    if area.get("type").and_then(Value::as_str) == Some("row") {
        area["children"] = Value::Array(blocks);
    } else {
        return false;
    }
    arrange_node(node, session, runners)
}

/// A node id as Herdr makes them: a letter (`p` pane, `s` split) and 32 hex digits.
fn new_id(kind: char) -> String {
    format!("{kind}{}", uuid::Uuid::new_v4().simple())
}

/// Changes the weights in the document; false when it has no session with runners below it.
pub(crate) fn arrange_tree(doc: &mut Value, session: &str, runners: &[String]) -> bool {
    let Some(spaces) = doc["spaces"].as_array_mut() else {
        return false;
    };
    for space in spaces {
        let Some(tabs) = space["tabs"].as_array_mut() else {
            continue;
        };
        for tab in tabs {
            if arrange_node(&mut tab["root"], session, runners) {
                return true;
            }
        }
    }
    false
}

/// Looks for the column holding the session's block with its runner area right below it.
fn arrange_node(node: &mut Value, session: &str, runners: &[String]) -> bool {
    let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) else {
        return false;
    };
    let at = children
        .iter()
        .position(|c| terminal_of(c) == Some(session));
    let is_column = node.get("type").and_then(Value::as_str) == Some("column");
    let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) else {
        return false;
    };
    if let (Some(at), true) = (at, is_column)
        && at + 1 < children.len()
    {
        let mut blocks = Vec::new();
        if !runner_blocks(&children[at + 1], runners, &mut blocks) {
            return false;
        }
        let total = weight(&children[at]) + weight(&children[at + 1]);
        set_weight(&mut children[at], total * (1.0 - ROW_SHARE));
        set_weight(&mut children[at + 1], total * ROW_SHARE);
        // Several runners: one flat row (splitting beside a runner nests rows), equal widths.
        if blocks.len() > 1 {
            let area = &mut children[at + 1];
            if area.get("type").and_then(Value::as_str) != Some("row") {
                return false;
            }
            for block in &mut blocks {
                set_weight(block, 1.0);
            }
            area["children"] = Value::Array(blocks);
        }
        return true;
    }
    children
        .iter_mut()
        .any(|child| arrange_node(child, session, runners))
}

/// Collects the runner blocks of a runner area (a block, or rows of blocks), left to right;
/// false if it holds anything else (then it isn't ours to change).
fn runner_blocks(node: &Value, runners: &[String], out: &mut Vec<Value>) -> bool {
    match node.get("type").and_then(Value::as_str) {
        Some("block") => match terminal_of(node) {
            Some(t) if runners.iter().any(|r| r == t) => {
                out.push(node.clone());
                true
            }
            _ => false,
        },
        Some("row") => node["children"]
            .as_array()
            .is_some_and(|kids| kids.iter().all(|k| runner_blocks(k, runners, out))),
        _ => false,
    }
}

fn terminal_of(node: &Value) -> Option<&str> {
    node.get("content")?.get("terminal")?.as_str()
}

fn weight(node: &Value) -> f64 {
    node.get("size")
        .and_then(|s| s.get("weight"))
        .and_then(Value::as_f64)
        .unwrap_or(1.0)
}

fn set_weight(node: &mut Value, weight: f64) {
    node["size"] = json!({ "weight": weight });
}

fn rpc(method: &str, params: Value) -> Result<Value> {
    let reply = rpc_raw(method, params)?;
    if let Some(error) = reply.get("error") {
        bail!("{method}: {error}");
    }
    Ok(reply["result"].clone())
}

/// One request to herdr-core over `hc connect` (JSON-RPC, one message per line).
fn rpc_raw(method: &str, params: Value) -> Result<Value> {
    let mut child = Command::new("hc")
        .arg("connect")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("cannot start hc")?;
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let mut stdin = child.stdin.take().context("no stdin")?;
    writeln!(stdin, "{request}")?;
    drop(stdin);
    let stdout = child.stdout.take().context("no stdout")?;
    let mut reply = None;
    for line in BufReader::new(stdout).lines() {
        let message: Value = serde_json::from_str(&line?)?;
        if message.get("id") == Some(&json!(1)) {
            reply = Some(message);
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    reply.context("no reply from herdr-core")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(terminal: &str) -> Value {
        json!({ "type": "block", "id": format!("p-{terminal}"), "content": { "terminal": terminal } })
    }

    fn doc(root: Value) -> Value {
        json!({ "spaces": [{ "tabs": [{ "id": "tab", "root": root }] }] })
    }

    fn runners(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn gives_the_row_a_quarter_and_equal_widths() {
        // A session above runners split beside each other (nested rows, as Herdr makes them).
        let mut d = doc(json!({ "type": "row", "id": "tab", "children": [
            { "type": "column", "id": "c", "size": { "weight": 2.0 }, "children": [
                block("t1"),
                { "type": "row", "id": "r", "children": [
                    block("r1"),
                    { "type": "row", "id": "r2", "children": [block("r2"), block("r3")] }
                ] }
            ] },
            block("other")
        ] }));
        assert!(arrange_tree(&mut d, "t1", &runners(&["r1", "r2", "r3"])));
        let column = &d["spaces"][0]["tabs"][0]["root"]["children"][0];
        assert_eq!(
            column["size"]["weight"], 2.0,
            "the session's own space is kept"
        );
        assert_eq!(column["children"][0]["size"]["weight"], 1.5);
        assert_eq!(column["children"][1]["size"]["weight"], 0.5);
        let row = &column["children"][1]["children"];
        let names: Vec<_> = row
            .as_array()
            .unwrap()
            .iter()
            .map(|b| terminal_of(b).unwrap())
            .collect();
        assert_eq!(names, ["r1", "r2", "r3"], "one flat row, left to right");
        assert!(
            row.as_array()
                .unwrap()
                .iter()
                .all(|b| b["size"]["weight"] == 1.0)
        );
    }

    #[test]
    fn places_a_runner_below_the_session_then_beside_the_others() {
        let mut d = doc(json!({ "type": "row", "id": "tab", "children": [
            { "type": "block", "id": "p-t1", "size": { "weight": 2.0 }, "content": { "terminal": "t1" } },
            block("other")
        ] }));
        assert!(place_tree(&mut d, "t1", "r1", &[]));
        let column = &d["spaces"][0]["tabs"][0]["root"]["children"][0];
        assert_eq!(column["type"], "column");
        assert_eq!(
            column["size"]["weight"], 2.0,
            "it takes the session's place and size"
        );
        assert_eq!(terminal_of(&column["children"][1]), Some("r1"));
        assert_eq!(column["children"][1]["size"]["weight"], 0.5);

        assert!(place_tree(&mut d, "t1", "r2", &runners(&["r1"])));
        let column = &d["spaces"][0]["tabs"][0]["root"]["children"][0];
        let row = &column["children"][1];
        assert_eq!(row["type"], "row");
        assert!(row["id"].as_str().unwrap().starts_with('s'));
        let names: Vec<_> = row["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| terminal_of(b).unwrap())
            .collect();
        assert_eq!(names, ["r1", "r2"]);
        assert_eq!(column["children"][0]["size"]["weight"], 1.5);
        assert_eq!(row["size"]["weight"], 0.5);
    }

    #[test]
    fn removes_a_runner_and_gives_the_session_its_space_back_after_the_last() {
        let mut d = doc(json!({ "type": "row", "id": "tab", "children": [
            { "type": "block", "id": "p-t1", "size": { "weight": 2.0 }, "content": { "terminal": "t1" } }
        ] }));
        assert!(place_tree(&mut d, "t1", "r1", &[]));
        assert!(place_tree(&mut d, "t1", "r2", &runners(&["r1"])));
        assert!(remove_tree(&mut d, "t1", "r1", &runners(&["r1", "r2"])));
        let row = &d["spaces"][0]["tabs"][0]["root"]["children"][0]["children"][1];
        let names: Vec<_> = row["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| terminal_of(b).unwrap())
            .collect();
        assert_eq!(names, ["r2"]);
        assert!(remove_tree(&mut d, "t1", "r2", &runners(&["r1", "r2"])));
        let root_child = &d["spaces"][0]["tabs"][0]["root"]["children"][0];
        assert_eq!(
            terminal_of(root_child),
            Some("t1"),
            "back to just the session"
        );
        assert_eq!(root_child["size"]["weight"], 2.0, "with its old size");
        assert!(
            !remove_tree(&mut d, "t1", "r2", &runners(&["r2"])),
            "nothing left to remove"
        );
    }

    #[test]
    fn leaves_other_layouts_alone() {
        let mut d = doc(
            json!({ "type": "column", "id": "tab", "children": [block("t1"), block("someone-else")] }),
        );
        let before = d.clone();
        assert!(!arrange_tree(&mut d, "t1", &runners(&["r1"])));
        assert_eq!(d, before);
        let mut side =
            doc(json!({ "type": "row", "id": "tab", "children": [block("t1"), block("r1")] }));
        assert!(
            !arrange_tree(&mut side, "t1", &runners(&["r1"])),
            "beside, not below"
        );
    }
}
