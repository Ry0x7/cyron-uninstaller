//! The rules behind the disk map and the duplicate finder.

use std::collections::HashSet;

use cyron_core::duplicates::DuplicateGroup;
use cyron_core::scan::ScanNode;

/// A path without the prefix Windows puts on long ones.
pub fn plain(path: &str) -> &str {
    path.strip_prefix(r"\\?\").unwrap_or(path)
}

/// The folder at the end of `trail`, a list of child positions from the root.
pub fn at<'a>(root: &'a ScanNode, trail: &[usize]) -> &'a ScanNode {
    trail.iter().fold(root, |node, index| node.children.get(*index).unwrap_or(node))
}

/// Takes a removed item out of the tree and its size out of every folder
/// above it. `path` is a [`plain`] one. Returns whether it was there.
pub fn take_out(node: &mut ScanNode, path: &str) -> bool {
    if let Some(index) = node.children.iter().position(|child| plain(&child.path) == path && !path.is_empty()) {
        let gone = node.children.remove(index);
        shrink(node, &gone);
        return true;
    }
    // Only one branch can hold the path, so skip the folders it isn't under.
    for index in 0..node.children.len() {
        let child = &mut node.children[index];
        if child.path.is_empty() || !path.starts_with(plain(&child.path)) {
            continue;
        }
        let before = (child.size, child.allocated, child.file_count, child.dir_count);
        if take_out(child, path) {
            let after = &node.children[index];
            let lost = (
                before.0 - after.size,
                before.1 - after.allocated,
                before.2 - after.file_count,
                before.3 - after.dir_count,
            );
            node.size = node.size.saturating_sub(lost.0);
            node.allocated = node.allocated.saturating_sub(lost.1);
            node.file_count = node.file_count.saturating_sub(lost.2);
            node.dir_count = node.dir_count.saturating_sub(lost.3);
            return true;
        }
    }
    false
}

fn shrink(node: &mut ScanNode, gone: &ScanNode) {
    node.size = node.size.saturating_sub(gone.size);
    node.allocated = node.allocated.saturating_sub(gone.allocated);
    node.file_count = node.file_count.saturating_sub(gone.file_count);
    node.dir_count = node.dir_count.saturating_sub(gone.dir_count);
}

/// One tile, as fractions of the whole map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A squarified treemap: areas match sizes, and tiles stay close to square.
/// `sizes` must be sorted largest first. `aspect` is the map's width / height.
pub fn tiles(sizes: &[u64], aspect: f64) -> Vec<Tile> {
    let total: f64 = sizes.iter().map(|size| *size as f64).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    // Work in a space as wide as the map really is, then scale back to 0..1.
    let areas: Vec<f64> = sizes.iter().map(|size| *size as f64 / total * aspect).collect();
    let (mut x, mut y, mut w, mut h) = (0.0, 0.0, aspect, 1.0);
    let mut out = Vec::with_capacity(sizes.len());
    let mut start = 0;
    while start < areas.len() {
        let side = f64::min(w, h);
        let worst = |row: &[f64]| {
            let sum: f64 = row.iter().sum();
            let (most, least) = (row[0], row[row.len() - 1].max(1e-12));
            f64::max(side * side * most / (sum * sum), sum * sum / (side * side * least))
        };
        let mut end = start + 1;
        while end < areas.len() && worst(&areas[start..=end]) <= worst(&areas[start..end]) {
            end += 1;
        }
        let sum: f64 = areas[start..end].iter().sum();
        let depth = sum / side;
        let mut along = 0.0;
        for area in &areas[start..end] {
            let length = area / depth;
            out.push(if w >= h {
                Tile { x: x / aspect, y: y + along, w: depth / aspect, h: length }
            } else {
                Tile { x: (x + along) / aspect, y, w: length / aspect, h: depth }
            });
            along += length;
        }
        if w >= h {
            x += depth;
            w -= depth;
        } else {
            y += depth;
            h -= depth;
        }
        start = end;
    }
    out
}

/// Ticks every copy but the oldest, which is most likely the original.
pub fn tick_extras(group: &DuplicateGroup, ticked: &mut HashSet<String>) {
    let keep = group
        .files
        .iter()
        .min_by_key(|file| (file.modified.unwrap_or(u64::MAX), file.path.len()))
        .map(|file| file.path.clone());
    for file in &group.files {
        if Some(&file.path) != keep.as_ref() && !file.hard_link {
            ticked.insert(file.path.clone());
        }
    }
}

/// At least one copy always stays, so the last unticked one can't be ticked.
pub fn is_last_copy(group: &DuplicateGroup, path: &str, ticked: &HashSet<String>) -> bool {
    !ticked.contains(path)
        && group.files.iter().filter(|file| !ticked.contains(&file.path)).count() <= 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use cyron_core::duplicates::DuplicateFile;

    fn node(path: &str, size: u64, children: Vec<ScanNode>) -> ScanNode {
        ScanNode {
            name: path.rsplit('\\').next().unwrap().into(),
            path: path.into(),
            kind: "dir".into(),
            size,
            allocated: size,
            file_count: 1,
            dir_count: 0,
            modified: None,
            children,
        }
    }

    #[test]
    fn removing_an_item_shrinks_every_folder_above_it() {
        let mut root = node(
            r"C:\a",
            100,
            vec![
                node(r"C:\a\bc", 30, vec![]),
                node(r"C:\a\b", 70, vec![node(r"C:\a\b\one", 40, vec![]), node(r"C:\a\b\two", 30, vec![])]),
            ],
        );
        assert!(take_out(&mut root, r"C:\a\b\one"));
        assert_eq!((root.size, at(&root, &[1]).size), (60, 30));
        assert_eq!(at(&root, &[0]).size, 30);
        assert!(!take_out(&mut root, r"C:\a\b\one"));
        assert!(!take_out(&mut root, ""));
    }

    #[test]
    fn tiles_fill_the_map_without_overlapping() {
        for aspect in [2.5, 0.6] {
            let sizes = [600, 300, 200, 100, 60, 40, 1];
            let map = tiles(&sizes, aspect);
            assert_eq!(map.len(), sizes.len());
            assert!((map.iter().map(|one| one.w * one.h).sum::<f64>() - 1.0).abs() < 1e-9);
            for (one, size) in map.iter().zip(sizes) {
                assert!((one.w * one.h - size as f64 / 1301.0).abs() < 1e-9);
                assert!(one.x >= -1e-9 && one.y >= -1e-9 && one.x + one.w <= 1.0 + 1e-9 && one.y + one.h <= 1.0 + 1e-9);
            }
            for (index, a) in map.iter().enumerate() {
                for b in &map[index + 1..] {
                    let across = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
                    let down = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
                    assert!(across < 1e-9 || down < 1e-9, "{a:?} {b:?}");
                }
            }
        }
        assert!(tiles(&[0, 0], 1.0).is_empty());
    }

    #[test]
    fn one_copy_always_stays() {
        let file = |path: &str, modified| DuplicateFile {
            path: path.into(),
            size: 5,
            allocated: 5,
            modified: Some(modified),
            hard_link: false,
        };
        let group = DuplicateGroup {
            id: "g".into(),
            size: 5,
            wasted: 10,
            files: vec![file("new", 9), file("old", 1), file("mid", 5)],
        };
        let mut ticked = HashSet::new();
        tick_extras(&group, &mut ticked);
        assert_eq!(ticked, HashSet::from(["new".to_string(), "mid".to_string()]));
        assert!(is_last_copy(&group, "old", &ticked));
        assert!(!is_last_copy(&group, "new", &ticked));
        ticked.remove("mid");
        assert!(!is_last_copy(&group, "old", &ticked));
    }
}
