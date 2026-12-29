# OTLP

| ftll-otlp | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs | export.blood and records.blood |
| src/metrics.rs | metrics.blood and metrics.c |

Use new(), set(address, data_dir), start, finish and log. Run Export.run
on a sender task, stop before joining and close the exporter after the join.
Supply Metrics and Network, using http.TlsNone for loopback. Read status
for delivery counters. metrics.c extracts three numbers from OS structures
Blood does not declare. The otel.http package supports JSON only for traces,
so the sender uses HttpStream directly for all three signals.
