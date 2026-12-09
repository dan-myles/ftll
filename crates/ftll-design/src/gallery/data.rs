use rune_kit::diff::{DiffState, FileDiff};

pub const STREAM: &str = "The migration adds one column, asked_by, to the decisions table, so an answer can find the captain that raised it even after the commander restarts. It is additive and safe to run while threads are live. Once you allow it I will run the commander tests, then open the pull request against main with the two commits split: the effect change first, the migration second.";

/// The reply streams as the backend flushes it.
pub const WORDS_PER_SECOND: f64 = 40.0;
/// Long enough to stream through a whole timed run.
pub const STREAM_SECONDS: f64 = 10.5;
pub const STREAM_WORDS: usize = (STREAM_SECONDS * WORDS_PER_SECOND) as usize;

pub const MID_STREAM: usize = 44;

pub fn streamed(words: usize) -> String {
    STREAM
        .split(' ')
        .cycle()
        .take(words)
        .collect::<Vec<_>>()
        .join(" ")
}

pub const ANSWER: &str = r#"## Answers reach the captain

The answer was recorded and then went nowhere. `Outbox::answer` removed the pending decision and returned nothing, so the captain that asked was never resumed.

- `answer` now returns the effect that delivers it.
- The captain resumes on `Event::Answered`.
- One migration adds **asked_by**, so delivery survives a restart.

```rust
pub fn answer(&mut self, id: DecisionId, a: Answer) -> Effects {
    let Some(asked) = self.pending.remove(&id) else {
        return Effects::none();
    };
    Effects::one(Effect::Deliver { to: asked.from, answer: a, attempt: 1 })
}
```

```diff
@@ -118,4 +118,6 @@ impl Captain {
         match event {
-            Event::Answered { .. } => {}
+            Event::Answered { decision, answer } => {
+                self.resume(decision, answer)
+            }
```
"#;

const OLD: &str = "impl Outbox {
    pub fn answer(&mut self, id: DecisionId, a: Answer) {
        self.pending.remove(&id);
    }

    pub fn waiting(&self) -> usize {
        self.pending.len()
    }
}
";

const NEW: &str = "impl Outbox {
    pub fn answer(&mut self, id: DecisionId, a: Answer) -> Effects {
        let Some(asked) = self.pending.remove(&id) else {
            return Effects::none();
        };
        Effects::one(Effect::Deliver {
            to: asked.from,
            answer: a,
        })
    }

    pub fn waiting(&self) -> usize {
        self.pending.len()
    }
}
";

const OLD_CAPTAIN: &str = "        match event {
            Event::Answered { .. } => {}
            Event::ThreadSettled { thread } => self.settle(thread),
        }
";

const NEW_CAPTAIN: &str = "        match event {
            Event::Answered { decision, answer } => {
                self.resume(decision, answer)
            }
            Event::ThreadSettled { thread } => self.settle(thread),
        }
";

pub fn diff() -> DiffState {
    DiffState::new(vec![
        FileDiff::from_texts("crates/ftll-commander/src/outbox.rs", OLD, NEW),
        FileDiff::from_texts("crates/ftll-commander/src/captain.rs", OLD_CAPTAIN, NEW_CAPTAIN),
    ])
}
