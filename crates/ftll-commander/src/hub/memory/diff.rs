//! A unified diff between two revisions of a memory file, with three lines of context: what the
//! Memory tab's history draws with the transcript's diff lines.

/// Lines of context around each change.
const CONTEXT: usize = 3;
/// The most cells the line table may take; past it the middle is one replacement.
const MAX_CELLS: usize = 4_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Same,
    Del,
    Add,
}

/// The edit script from `old` to `new`, by line.
fn script<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(Op, &'a str)> {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (a, b) = (&old[prefix..old.len() - suffix], &new[prefix..new.len() - suffix]);
    let mut out: Vec<(Op, &str)> = old[..prefix].iter().map(|l| (Op::Same, *l)).collect();
    if a.len().saturating_mul(b.len()) > MAX_CELLS {
        out.extend(a.iter().map(|l| (Op::Del, *l)));
        out.extend(b.iter().map(|l| (Op::Add, *l)));
    } else {
        // Longest common subsequence, from the end, so the walk below goes forward.
        let width = b.len() + 1;
        let mut table = vec![0u16; (a.len() + 1) * width];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                table[i * width + j] = if a[i] == b[j] {
                    table[(i + 1) * width + j + 1] + 1
                } else {
                    table[(i + 1) * width + j].max(table[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                out.push((Op::Same, a[i]));
                i += 1;
                j += 1;
            } else if i < a.len() && (j == b.len() || table[(i + 1) * width + j] >= table[i * width + j + 1])
            {
                // Removed lines before the lines that replace them.
                out.push((Op::Del, a[i]));
                i += 1;
            } else {
                out.push((Op::Add, b[j]));
                j += 1;
            }
        }
    }
    out.extend(old[old.len() - suffix..].iter().map(|l| (Op::Same, *l)));
    out
}

/// `old` to `new` as unified diff hunks (`@@ -a,b +c,d @@`, then ` `, `-` and `+` lines), with no
/// file headers. Empty when they are the same.
pub fn unified(old: &str, new: &str) -> String {
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let ops = script(&old, &new);
    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, (op, _))| *op != Op::Same)
        .map(|(n, _)| n)
        .collect();
    let mut out = String::new();
    let mut at = 0;
    while at < changed.len() {
        let start = changed[at].saturating_sub(CONTEXT);
        let mut end = changed[at];
        while at < changed.len() && changed[at] <= end + 2 * CONTEXT {
            end = changed[at];
            at += 1;
        }
        let end = (end + CONTEXT + 1).min(ops.len());
        // Where the hunk starts in each file: lines before it that each side has.
        let old_start = ops[..start].iter().filter(|(op, _)| *op != Op::Add).count();
        let new_start = ops[..start].iter().filter(|(op, _)| *op != Op::Del).count();
        let hunk = &ops[start..end];
        let old_len = hunk.iter().filter(|(op, _)| *op != Op::Add).count();
        let new_len = hunk.iter().filter(|(op, _)| *op != Op::Del).count();
        let from = |start: usize, len: usize| if len == 0 { start } else { start + 1 };
        out.push_str(&format!(
            "@@ -{},{old_len} +{},{new_len} @@\n",
            from(old_start, old_len),
            from(new_start, new_len)
        ));
        for (op, line) in hunk {
            let sign = match op {
                Op::Same => ' ',
                Op::Del => '-',
                Op::Add => '+',
            };
            out.push(sign);
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_one_hunk_with_its_context() {
        let old = "a\nb\nc\nd\ne\nf\ng\nh\n";
        let new = "a\nb\nc\nd\nE\nf\ng\nh\ni\n";
        assert_eq!(
            unified(old, new),
            "@@ -2,7 +2,8 @@\n b\n c\n d\n-e\n+E\n f\n g\n h\n+i\n"
        );
        assert_eq!(unified("x\n", "x\n"), "");
        assert_eq!(unified("", "one\n"), "@@ -0,0 +1,1 @@\n+one\n");
    }
}
