//! The folder picker's model: a file tree from the top of the file system (`/`, or the drives
//! on Windows), opened down to a folder, like JetBrains' "Select Path" dialog. Folders load
//! when opened. Only the standard library's paths and listings, so it works the same on Linux,
//! macOS and Windows.

use std::path::{Path, PathBuf};

use crate::input::editor::Editor;

type NodeId = usize;

struct Node {
    name: String,
    path: PathBuf,
    is_dir: bool,
    hidden: bool,
    depth: usize,
    parent: Option<NodeId>,
    expanded: bool,
    /// `None` until the folder is first opened.
    children: Option<Vec<NodeId>>,
    /// Why the folder could not be listed (no permission, gone).
    error: Option<String>,
}

/// One visible row of the tree, for drawing.
pub struct Row<'a> {
    pub id: NodeId,
    pub name: &'a str,
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
    pub error: Option<&'a str>,
}

/// Where keys go: the path field above the tree, or the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Tree,
    Field,
}

pub struct FileTree {
    nodes: Vec<Node>,
    roots: Vec<NodeId>,
    selected: NodeId,
    pub show_hidden: bool,
    pub focus: Focus,
    /// The selected path, which can also be typed; a typed path that exists is shown in the
    /// tree.
    pub field: Editor,
    /// First visible row drawn, and whether it follows the selection (not after the wheel).
    pub scroll: usize,
    pub follow_selection: bool,
    /// Letters typed in the tree within a moment of each other: jump to a name starting so.
    find: String,
    find_at: i64,
}

/// Letters typed further apart than this start a new search in the tree.
const FIND_PAUSE_MS: i64 = 1000;

impl FileTree {
    /// The tree opened down to `dir`, with `dir` selected.
    pub fn open(dir: &Path) -> Self {
        let mut tree = Self {
            nodes: Vec::new(),
            roots: Vec::new(),
            selected: 0,
            show_hidden: false,
            focus: Focus::Tree,
            field: Editor::default(),
            scroll: 0,
            follow_selection: true,
            find: String::new(),
            find_at: 0,
        };
        for root in top_level() {
            let id = tree.add(root.display().to_string(), root, true, false, None);
            tree.roots.push(id);
        }
        if !tree.show_path(dir) {
            tree.select(tree.roots.first().copied().unwrap_or(0));
        }
        tree
    }

    /// The rows shown: the roots and, under each open folder, its children.
    pub fn rows(&self) -> Vec<Row<'_>> {
        // Hidden folders on the way to the selection stay visible (a folder inside `.config`).
        let mut on_path = vec![self.selected];
        while let Some(parent) = self
            .nodes
            .get(*on_path.last().unwrap())
            .and_then(|n| n.parent)
        {
            on_path.push(parent);
        }
        let mut rows = Vec::new();
        let mut stack: Vec<NodeId> = self.roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let node = &self.nodes[id];
            if node.hidden && !self.show_hidden && !on_path.contains(&id) {
                continue;
            }
            rows.push(Row {
                id,
                name: &node.name,
                depth: node.depth,
                is_dir: node.is_dir,
                expanded: node.expanded,
                error: node.error.as_deref(),
            });
            if node.expanded
                && let Some(children) = &node.children
            {
                stack.extend(children.iter().rev());
            }
        }
        rows
    }

    pub fn selected(&self) -> NodeId {
        self.selected
    }

    /// The folder to change to: the typed path when it exists (a file's folder for a file),
    /// otherwise the selection's.
    pub fn target(&self) -> Option<PathBuf> {
        let typed = PathBuf::from(self.field.text());
        let path = if typed.exists() {
            typed
        } else {
            self.nodes.get(self.selected)?.path.clone()
        };
        if path.is_dir() {
            Some(path)
        } else {
            path.parent().map(Path::to_path_buf)
        }
    }

    pub fn move_by(&mut self, delta: isize) {
        let rows = self.rows();
        if rows.is_empty() {
            return;
        }
        let at = rows.iter().position(|r| r.id == self.selected).unwrap_or(0);
        let to = (at as isize + delta).clamp(0, rows.len() as isize - 1) as usize;
        let id = rows[to].id;
        self.select(id);
    }

    pub fn select(&mut self, id: NodeId) {
        if id >= self.nodes.len() {
            return;
        }
        self.selected = id;
        self.follow_selection = true;
        self.field
            .set_text(&self.nodes[id].path.display().to_string());
    }

    /// → : opens a closed folder, or steps into an open one.
    pub fn right(&mut self) {
        let id = self.selected;
        if !self.nodes[id].is_dir {
            return;
        }
        if !self.nodes[id].expanded {
            self.expand(id);
        } else if let Some(&first) = self.visible_children(id).first() {
            self.select(first);
        }
    }

    /// ← : closes an open folder, or steps out to the parent.
    pub fn left(&mut self) {
        let id = self.selected;
        if self.nodes[id].expanded {
            self.nodes[id].expanded = false;
        } else if let Some(parent) = self.nodes[id].parent {
            self.select(parent);
        }
    }

    pub fn toggle(&mut self, id: NodeId) {
        if self.nodes[id].expanded {
            self.nodes[id].expanded = false;
            // A selection inside the closed folder moves up to it.
            if self.is_inside(self.selected, id) {
                self.select(id);
            }
        } else {
            self.expand(id);
        }
    }

    /// The path field changed: show the typed path in the tree when it exists.
    pub fn field_changed(&mut self) {
        let typed = PathBuf::from(self.field.text());
        if typed.is_absolute() && typed.exists() {
            let text = self.field.text().to_string();
            if self.show_path(&typed) {
                // Keep what was typed (a trailing separator, say), not the node's spelling.
                if self.field.text() != text {
                    self.field.set_text(&text);
                }
            }
        }
    }

    /// Typing in the tree jumps to the next row whose name starts with the letters typed.
    pub fn find(&mut self, c: char, now: i64) {
        if now - self.find_at > FIND_PAUSE_MS {
            self.find.clear();
        }
        self.find_at = now;
        self.find.extend(c.to_lowercase());
        let rows = self.rows();
        let at = rows.iter().position(|r| r.id == self.selected).unwrap_or(0);
        // A single letter moves past the current row, so pressing it again cycles.
        let skip = usize::from(self.find.chars().count() == 1);
        let hit = (0..rows.len())
            .map(|i| &rows[(at + skip + i) % rows.len()])
            .find(|r| r.name.to_lowercase().starts_with(&self.find))
            .map(|r| r.id);
        if let Some(id) = hit {
            self.select(id);
        }
    }

    /// Opens the tree down to `path` and selects it. When part of the path is spelled differently
    /// on disk (a Windows short name such as `RUNNER~1`), it follows the real path instead.
    /// False if the path is not under any root.
    fn show_path(&mut self, path: &Path) -> bool {
        match self.reveal(path) {
            Some(true) => true,
            partly => match crate::platform::real_path(path) {
                Some(real) if real != path => self.reveal(&real).is_some() || partly.is_some(),
                _ => partly.is_some(),
            },
        }
    }

    /// Opens every folder down to `path`, as far as the tree has it, and selects the deepest one.
    /// `Some(true)` when it got all the way, `None` when the path is not under any root.
    fn reveal(&mut self, path: &Path) -> Option<bool> {
        let mut chain: Vec<&Path> = path.ancestors().collect();
        chain.reverse();
        let mut at = self
            .roots
            .iter()
            .copied()
            .find(|&r| same_path(&self.nodes[r].path, chain[0]))?;
        let mut whole = true;
        for step in &chain[1..] {
            self.expand(at);
            let next = self.nodes[at]
                .children
                .iter()
                .flatten()
                .copied()
                .find(|&c| same_path(&self.nodes[c].path, step));
            match next {
                Some(c) => at = c,
                None => {
                    whole = false;
                    break;
                }
            }
        }
        self.select(at);
        Some(whole)
    }

    fn expand(&mut self, id: NodeId) {
        if !self.nodes[id].is_dir {
            return;
        }
        self.nodes[id].expanded = true;
        if self.nodes[id].children.is_some() {
            return;
        }
        let depth = self.nodes[id].depth + 1;
        let children = match list(&self.nodes[id].path) {
            Ok(entries) => entries
                .into_iter()
                .map(|e| self.add_child(e, depth, id))
                .collect(),
            Err(e) => {
                self.nodes[id].error = Some(e.kind().to_string());
                Vec::new()
            }
        };
        self.nodes[id].children = Some(children);
    }

    fn add_child(&mut self, e: Listed, depth: usize, parent: NodeId) -> NodeId {
        let id = self.add(e.name, e.path, e.is_dir, e.hidden, Some(parent));
        self.nodes[id].depth = depth;
        id
    }

    fn add(
        &mut self,
        name: String,
        path: PathBuf,
        is_dir: bool,
        hidden: bool,
        parent: Option<NodeId>,
    ) -> NodeId {
        self.nodes.push(Node {
            name,
            path,
            is_dir,
            hidden,
            depth: 0,
            parent,
            expanded: false,
            children: None,
            error: None,
        });
        self.nodes.len() - 1
    }

    fn visible_children(&self, id: NodeId) -> Vec<NodeId> {
        self.nodes[id]
            .children
            .iter()
            .flatten()
            .copied()
            .filter(|&c| self.show_hidden || !self.nodes[c].hidden)
            .collect()
    }

    fn is_inside(&self, mut id: NodeId, ancestor: NodeId) -> bool {
        while let Some(parent) = self.nodes[id].parent {
            if parent == ancestor {
                return true;
            }
            id = parent;
        }
        false
    }
}

/// Paths compare without case on Windows (`C:\Users` is `c:\users`).
fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
    } else {
        a == b
    }
}

struct Listed {
    name: String,
    path: PathBuf,
    is_dir: bool,
    hidden: bool,
}

/// A folder's entries: folders first, then files, each sorted without case.
fn list(dir: &Path) -> std::io::Result<Vec<Listed>> {
    let mut entries: Vec<Listed> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| {
            let path = e.path();
            Listed {
                name: e.file_name().to_string_lossy().into_owned(),
                is_dir: path.is_dir(),
                hidden: crate::platform::is_hidden(&e),
                path,
            }
        })
        .collect();
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
    Ok(entries)
}

/// `/` on Unix; the drives that exist on Windows.
fn top_level() -> Vec<PathBuf> {
    if !cfg!(windows) {
        return vec![PathBuf::from("/")];
    }
    (b'A'..=b'Z')
        .map(|l| PathBuf::from(format!("{}:\\", l as char)))
        .filter(|d| d.is_dir())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(tree: &FileTree) -> Vec<String> {
        tree.rows()
            .iter()
            .map(|r| format!("{}{}", "  ".repeat(r.depth), r.name))
            .collect()
    }

    #[test]
    fn opens_down_to_a_folder_and_browses() {
        let root = std::env::temp_dir().join(format!("blockterm-tree-{}", std::process::id()));
        for d in ["b/inner", "A", ".hidden"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("file.txt"), "").unwrap();
        std::fs::write(root.join("b/note.md"), "").unwrap();
        // As the tree spells it (the temp folder can be a link, or a short name on Windows).
        let root = crate::platform::real_path(&root).unwrap();

        let mut tree = FileTree::open(&root.join("b"));
        assert_eq!(tree.field.text(), root.join("b").display().to_string());
        let rows = names(&tree);
        let at = rows.iter().position(|r| r.trim() == "b").unwrap();
        let depth = (rows[at].len() - 1) / 2;
        let indent = |d: usize, name: &str| format!("{}{name}", "  ".repeat(d));
        assert_eq!(
            rows[at - 1],
            indent(depth, "A"),
            "folders first, no case, no hidden"
        );
        assert_eq!(rows[at + 1], indent(depth, "file.txt"), "b is not open yet");

        tree.right();
        let rows = names(&tree);
        assert_eq!(rows[at + 1], indent(depth + 1, "inner"));
        assert_eq!(rows[at + 2], indent(depth + 1, "note.md"));
        tree.right();
        assert_eq!(
            tree.field.text(),
            root.join("b").join("inner").display().to_string()
        );
        assert_eq!(tree.target(), Some(root.join("b").join("inner")));
        tree.move_by(1);
        assert_eq!(tree.target(), Some(root.join("b")), "a file's folder");
        tree.left();
        tree.left();
        assert_eq!(tree.field.text(), root.join("b").display().to_string());

        tree.show_hidden = true;
        assert!(names(&tree).contains(&indent(depth, ".hidden")));
        tree.show_hidden = false;
        std::fs::create_dir_all(root.join(".hidden").join("deep")).unwrap();
        let inside = FileTree::open(&root.join(".hidden").join("deep"));
        assert!(
            names(&inside).contains(&indent(depth, ".hidden")),
            "on the way: shown"
        );
        assert!(names(&inside).contains(&indent(depth + 1, "deep")));

        tree.field.set_text(&root.join("A").display().to_string());
        tree.field_changed();
        assert_eq!(tree.target(), Some(root.join("A")));
        tree.find('f', 0);
        assert_eq!(
            tree.field.text(),
            root.join("file.txt").display().to_string()
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
