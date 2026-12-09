//! Edits as transactions of before/after element states, with undo and redo.
//!
//! Every change to the scene goes through `Document`: `begin` a transaction, `put` or `delete`
//! elements any number of times (a drag puts the same element on every mouse move), then
//! `commit`. The transaction keeps each element's state from before its first change and after
//! its last, so a whole drag is one undo step.

use std::collections::HashMap;

use crate::element::Element;
use crate::scene::Scene;

#[derive(Clone, Debug)]
pub struct Change {
    pub before: Option<Element>,
    pub after: Option<Element>,
}

#[derive(Clone, Debug)]
pub struct Transaction {
    pub label: String,
    pub changes: Vec<Change>,
}

struct Pending {
    label: String,
    before: HashMap<String, Option<Element>>,
    order: Vec<String>,
}

#[derive(Default)]
pub struct Document {
    pub scene: Scene,
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
    pending: Option<Pending>,
}

const MAX_UNDO: usize = 500;

impl Document {
    pub fn new(scene: Scene) -> Self {
        Self { scene, ..Default::default() }
    }

    /// Starts a transaction. An open one is committed first.
    pub fn begin(&mut self, label: &str) -> Vec<Element> {
        let saved = if self.pending.is_some() { self.commit() } else { Vec::new() };
        self.pending = Some(Pending { label: label.to_string(), before: HashMap::new(), order: Vec::new() });
        saved
    }

    pub fn in_transaction(&self) -> bool {
        self.pending.is_some()
    }

    /// Renames the open transaction (e.g. "Select" turns into "Move" once the drag moves).
    pub fn relabel(&mut self, label: &str) {
        if let Some(p) = &mut self.pending {
            p.label = label.to_string();
        }
    }

    fn record(&mut self, id: &str) {
        if self.pending.is_none() {
            self.begin("Edit");
        }
        let before = self.scene.get(id).cloned();
        let p = self.pending.as_mut().unwrap();
        if !p.before.contains_key(id) {
            p.before.insert(id.to_string(), before);
            p.order.push(id.to_string());
        }
    }

    /// Inserts or replaces an element (bumps its version).
    pub fn put(&mut self, mut e: Element) {
        self.record(&e.id);
        if self.scene.get(&e.id).is_some() {
            e.touch();
        }
        self.scene.put(e);
    }

    pub fn delete(&mut self, id: &str) {
        let Some(mut e) = self.scene.get(id).cloned() else { return };
        if e.is_deleted {
            return;
        }
        self.record(id);
        e.is_deleted = true;
        e.touch();
        self.scene.put(e);
    }

    /// Ends the transaction. Returns the changed elements (their new states) for saving.
    pub fn commit(&mut self) -> Vec<Element> {
        let Some(p) = self.pending.take() else { return Vec::new() };
        let mut changes = Vec::new();
        let mut saved = Vec::new();
        for id in p.order {
            let before = p.before.get(&id).cloned().flatten();
            let after = self.scene.get(&id).cloned();
            let same = match (&before, &after) {
                (Some(b), Some(a)) => b.version == a.version,
                (None, None) => true,
                _ => false,
            };
            if same {
                continue;
            }
            if let Some(a) = &after {
                saved.push(a.clone());
            }
            changes.push(Change { before, after });
        }
        if !changes.is_empty() {
            self.undo.push(Transaction { label: p.label, changes });
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        saved
    }

    /// Throws the open transaction away and restores what it changed.
    pub fn cancel(&mut self) -> Vec<Element> {
        let Some(p) = self.pending.take() else { return Vec::new() };
        let mut restored = Vec::new();
        for id in p.order {
            if let Some(before) = p.before.get(&id).cloned() {
                let e = match before {
                    Some(b) => b,
                    None => match self.scene.get(&id).cloned() {
                        Some(mut a) => {
                            a.is_deleted = true;
                            a
                        }
                        None => continue,
                    },
                };
                restored.push(e.clone());
                self.scene.put(e);
            }
        }
        restored
    }

    fn apply(&mut self, tx: &Transaction, forward: bool) -> Vec<Element> {
        let mut out = Vec::new();
        for c in &tx.changes {
            let (target, other) = if forward { (&c.after, &c.before) } else { (&c.before, &c.after) };
            let mut e = match (target, other) {
                (Some(t), _) => t.clone(),
                (None, Some(o)) => {
                    let mut d = o.clone();
                    d.is_deleted = true;
                    d
                }
                (None, None) => continue,
            };
            // Versions only go up, so a store or a peer sees the undo as a new change.
            let current = self.scene.get(&e.id).map(|x| x.version).unwrap_or(0);
            e.version = current.max(e.version);
            e.touch();
            out.push(e.clone());
            self.scene.put(e);
        }
        out
    }

    /// Undoes the last transaction. Returns its label and the changed elements.
    pub fn undo(&mut self) -> Option<(String, Vec<Element>)> {
        let mut saved = self.commit();
        let tx = self.undo.pop()?;
        saved.extend(self.apply(&tx, false));
        let label = tx.label.clone();
        self.redo.push(tx);
        Some((label, saved))
    }

    pub fn redo(&mut self) -> Option<(String, Vec<Element>)> {
        let tx = self.redo.pop()?;
        let saved = self.apply(&tx, true);
        let label = tx.label.clone();
        self.undo.push(tx);
        Some((label, saved))
    }

    /// How many steps can be undone (tells whether a step is still the latest).
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|t| t.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|t| t.label.as_str())
    }
}
