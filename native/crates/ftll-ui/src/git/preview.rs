//! Limit the rows Rune indexes when opening a large patch. Keep the original files so
//! Find, a direct file link and Load more can all reveal the complete patch.
use rune_kit::diff::FileDiff;

pub const LIMIT: usize = 20_000;

pub fn first(files: &mut Vec<FileDiff>) -> Option<Vec<FileDiff>> {
    let mut remaining = LIMIT;
    for (file, change) in files.iter().enumerate() {
        for (index, hunk) in change.hunks.iter().enumerate() {
            if hunk.lines.len() <= remaining {
                remaining -= hunk.lines.len();
                continue;
            }
            let mut full = std::mem::take(files);
            *files = full[..file].to_vec();
            if remaining > 0 || index > 0 {
                let cut = &mut full[file];
                // Clone just the prefix, even for a single hunk with millions of lines.
                let tail = cut.hunks.split_off(index + usize::from(remaining > 0));
                let lines = (remaining > 0).then(|| cut.hunks[index].lines.split_off(remaining));
                let mut shown = cut.clone();
                if let Some(lines) = lines {
                    cut.hunks[index].lines.extend(lines);
                    let h = &mut shown.hunks[index];
                    h.old_count = h.lines.iter().filter(|l| l.old.is_some()).count() as u32;
                    h.new_count = h.lines.iter().filter(|l| l.new.is_some()).count() as u32;
                }
                cut.hunks.extend(tail);
                files.push(shown);
            }
            return Some(full);
        }
    }
    None
}
