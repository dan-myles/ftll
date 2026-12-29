# ftll-retry

| Rust | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs | src/retry.blood |

Use `ftll.retry.Backoff.standard()` for the 200 ms to 10 s schedule.
`ceiling` and `Retry.next_wait_ms` return milliseconds. `delay_ns` takes
a uniform sample and returns nanoseconds for the scheduler.
