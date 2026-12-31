//! Which groups are open, shown by a color: on the cards, in the list of tabs, and further down
//! where the group is kept.

use std::collections::{HashMap, HashSet};

use gpui_kit::*;

use super::TablarView;

/// In the order in which they are used. No yellow, which means "selected". White text is
/// readable on all of them, and they are the same in light and dark mode.
const COLORS: [u32; 6] = [0xd52b1e, 0x0b4ea2, 0x00795c, 0xc24e00, 0x0077a8, 0x7a3b7d];

/// Every group keeps its color until its last tab is closed.
#[derive(Default)]
pub(super) struct GroupColors(HashMap<String, usize>);

impl GroupColors {
    /// `open` has the ids of the open groups.
    pub(super) fn update(&mut self, open: Vec<String>) {
        let ids: HashSet<&String> = open.iter().collect();
        self.0.retain(|id, _| ids.contains(id));
        for id in open {
            if !self.0.contains_key(&id) {
                let color = self.next();
                self.0.insert(id, color);
            }
        }
    }

    /// The first one of the colors that the fewest groups have.
    fn next(&self) -> usize {
        let uses = |color: &usize| self.0.values().filter(|c| *c == color).count();
        (0..COLORS.len()).min_by_key(uses).unwrap_or(0)
    }

    pub(super) fn get(&self, group_id: &str) -> Option<Hsla> {
        self.0.get(group_id).map(|color| rgb(COLORS[*color]).into())
    }
}

impl TablarView {
    /// Gives every open group a color. Pages that are in several groups count for the one that
    /// they are shown in.
    pub(super) fn color_groups(&mut self, cx: &App) {
        let tablar = self.model.read(cx).tablar();
        let mut open = Vec::new();
        for window in tablar.open_windows() {
            let tabs = self.with_closed_tabs(&window);
            for (group, _) in tablar.sections(tabs) {
                open.extend(group.map(|group| group.id.clone()));
            }
        }
        self.group_colors.update(open);
    }
}

#[cfg(test)]
mod tests {
    use super::{COLORS, GroupColors};

    #[test]
    fn open_groups_keep_different_colors() {
        let ids = |range: std::ops::Range<usize>| -> Vec<String> {
            range.map(|i| format!("group {i}")).collect()
        };
        let mut colors = GroupColors::default();
        colors.update(ids(0..COLORS.len()));
        let color = |colors: &GroupColors, i: usize| colors.get(&format!("group {i}"));
        let first: Vec<_> = (0..COLORS.len()).map(|i| color(&colors, i)).collect();
        for (i, color) in first.iter().enumerate() {
            assert!(color.is_some() && !first[..i].contains(color), "none twice");
        }

        // one is closed, and another one opened
        colors.update(ids(1..COLORS.len() + 1));
        assert_eq!(color(&colors, 0), None);
        assert_eq!(color(&colors, COLORS.len()), first[0], "the free one");
        assert_eq!(color(&colors, 1), first[1]);
    }
}
