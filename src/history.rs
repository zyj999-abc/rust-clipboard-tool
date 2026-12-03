use serde::{Deserialize, Serialize};

pub const MAX_ENTRIES: usize = 200;
pub const MAX_TEXT_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClipboardEntry {
    pub id: u64,
    pub text: String,
    pub pinned: bool,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct History {
    entries: Vec<ClipboardEntry>,
    next_id: u64,
}

impl Default for History {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 1,
        }
    }
}

impl History {
    pub fn record(&mut self, text: &str, now: u64) -> bool {
        let Some(text) = clean_text(text) else {
            return false;
        };

        let mut entry = if let Some(index) = self.entries.iter().position(|item| item.text == text)
        {
            let mut entry = self.entries.remove(index);
            entry.updated_at = now;
            entry
        } else {
            let id = self.next_id;
            self.next_id = self.next_id.saturating_add(1).max(1);
            ClipboardEntry {
                id,
                text,
                pinned: false,
                updated_at: now,
            }
        };

        entry.updated_at = now;
        let id = entry.id;
        let pinned = entry.pinned;
        self.entries.push(entry);
        self.sort();
        self.enforce_limit();
        pinned || self.entries.iter().any(|item| item.id == id)
    }

    pub fn entries(&self) -> &[ClipboardEntry] {
        &self.entries
    }

    pub fn entry(&self, id: u64) -> Option<&ClipboardEntry> {
        self.entries.iter().find(|item| item.id == id)
    }

    pub fn filtered(&self, query: &str) -> Vec<&ClipboardEntry> {
        let query = query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|entry| query.is_empty() || entry.text.to_lowercase().contains(query.as_str()))
            .collect()
    }

    pub fn toggle_pin(&mut self, id: u64) -> Option<bool> {
        let entry = self.entries.iter_mut().find(|item| item.id == id)?;
        entry.pinned = !entry.pinned;
        let pinned = entry.pinned;
        self.sort();
        Some(pinned)
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let previous_len = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        self.entries.len() != previous_len
    }

    pub fn clear_unpinned(&mut self) -> usize {
        let previous_len = self.entries.len();
        self.entries.retain(|entry| entry.pinned);
        previous_len - self.entries.len()
    }

    pub fn pinned_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.pinned).count()
    }

    pub fn merge(&mut self, imported: &History) -> (usize, usize) {
        let mut added_ids = Vec::new();
        let mut merged = 0;
        for incoming in imported.entries() {
            let Some(text) = clean_text(&incoming.text) else {
                continue;
            };
            if let Some(existing) = self.entries.iter_mut().find(|entry| entry.text == text) {
                existing.pinned |= incoming.pinned;
                existing.updated_at = existing.updated_at.max(incoming.updated_at);
                merged += 1;
                continue;
            }
            let id = self.next_id;
            self.next_id = self.next_id.saturating_add(1).max(1);
            self.entries.push(ClipboardEntry {
                id,
                text,
                pinned: incoming.pinned,
                updated_at: incoming.updated_at,
            });
            added_ids.push(id);
        }
        self.sort();
        self.enforce_limit();
        let added = added_ids
            .into_iter()
            .filter(|id| self.entries.iter().any(|entry| entry.id == *id))
            .count();
        (added, merged)
    }

    pub fn normalize(&mut self) {
        for entry in &mut self.entries {
            if let Some(text) = clean_text(&entry.text) {
                entry.text = text;
            }
        }
        self.entries.retain(|entry| !entry.text.trim().is_empty());
        self.sort();
        self.enforce_limit();
        let max_id = self.entries.iter().map(|entry| entry.id).max().unwrap_or(0);
        self.next_id = self.next_id.max(max_id.saturating_add(1)).max(1);
    }

    fn sort(&mut self) {
        self.entries.sort_by(|left, right| {
            right
                .pinned
                .cmp(&left.pinned)
                .then_with(|| right.updated_at.cmp(&left.updated_at))
                .then_with(|| right.id.cmp(&left.id))
        });
    }

    fn enforce_limit(&mut self) {
        while self.entries.len() > MAX_ENTRIES {
            let index = self
                .entries
                .iter()
                .rposition(|entry| !entry.pinned)
                .unwrap_or(self.entries.len() - 1);
            self.entries.remove(index);
        }
    }
}

fn clean_text(text: &str) -> Option<String> {
    let mut text = text.replace('\0', "");
    if text.trim().is_empty() {
        return None;
    }
    if text.len() > MAX_TEXT_BYTES {
        let mut end = MAX_TEXT_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_empty_and_blank_text() {
        let mut history = History::default();
        assert!(!history.record("", 1));
        assert!(!history.record(" \n\t", 2));
        assert!(history.entries().is_empty());
    }

    #[test]
    fn duplicate_moves_existing_entry_and_preserves_pin() {
        let mut history = History::default();
        history.record("first", 1);
        history.record("second", 2);
        let first_id = history.entries()[1].id;
        assert_eq!(history.toggle_pin(first_id), Some(true));
        assert!(history.record("first", 3));
        assert_eq!(history.entries().len(), 2);
        assert_eq!(history.entries()[0].text, "first");
        assert!(history.entries()[0].pinned);
        assert_eq!(history.entries()[0].updated_at, 3);
    }

    #[test]
    fn capacity_evicts_oldest_unpinned_entry() {
        let mut history = History::default();
        for index in 0..MAX_ENTRIES {
            assert!(history.record(&format!("item-{index}"), index as u64));
        }
        let pinned_id = history.entries().last().unwrap().id;
        history.toggle_pin(pinned_id);
        assert!(history.record("new-item", 1_000));
        assert_eq!(history.entries().len(), MAX_ENTRIES);
        assert!(history.entries().iter().any(|entry| entry.id == pinned_id));
        assert!(history
            .entries()
            .iter()
            .any(|entry| entry.text == "new-item"));
        assert!(!history.entries().iter().any(|entry| entry.text == "item-1"));
        assert!(history
            .entries()
            .iter()
            .any(|entry| entry.text == "item-198"));
    }

    #[test]
    fn search_is_case_insensitive() {
        let mut history = History::default();
        history.record("Hello Rust", 1);
        history.record("其他内容", 2);
        let results = history.filtered(" rust ");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].text, "Hello Rust");
    }

    #[test]
    fn clear_unpinned_keeps_pinned_entries() {
        let mut history = History::default();
        history.record("pinned", 1);
        history.record("temporary", 2);
        let pinned_id = history.entry(history.entries()[1].id).unwrap().id;
        history.toggle_pin(pinned_id);
        assert_eq!(history.clear_unpinned(), 1);
        assert_eq!(history.entries().len(), 1);
        assert_eq!(history.entries()[0].text, "pinned");
    }

    #[test]
    fn merge_adds_new_entries_and_combines_duplicates() {
        let mut current = History::default();
        current.record("shared", 10);
        current.record("current", 20);
        let shared_id = current.entries()[1].id;
        current.toggle_pin(shared_id);

        let mut imported = History::default();
        imported.record("shared", 5);
        imported.record("imported", 30);
        let imported_id = imported.entries()[0].id;
        imported.toggle_pin(imported_id);

        assert_eq!(current.merge(&imported), (1, 1));
        assert_eq!(current.entries().len(), 3);
        let shared = current.entry(shared_id).unwrap();
        assert!(shared.pinned);
        assert_eq!(shared.updated_at, 10);
        assert!(current
            .entries()
            .iter()
            .any(|entry| entry.text == "imported" && entry.pinned));
    }

    #[test]
    fn truncates_long_text_on_utf8_boundary() {
        let mut history = History::default();
        let text = "好".repeat(MAX_TEXT_BYTES);
        assert!(history.record(&text, 1));
        let stored = &history.entries()[0].text;
        assert!(stored.len() <= MAX_TEXT_BYTES);
        assert!(stored.is_char_boundary(stored.len()));
    }
}
