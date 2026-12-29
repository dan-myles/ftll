# Blobs

| ftll-blobs | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs | blobs.blood, lanes.blood and blobs_tests.blood |

Use Blobs with a directory and protocol BlobId. The host provides Transfer
from its link dispatcher. It owns request multiplexing, credit and cancellation.
Send waits for credit or a reply, and accepted returns the final reply even
if the peer already had the blob and stopped reading.
