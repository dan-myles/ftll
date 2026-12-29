# Pairing links

The desktop pairing view and the terminal previously used separate Rust
callers of the QR encoder. Both now use pairing_code in code.blood, extracted
from the Blood design package. The design wrapper keeps its Qr type.
The CLI prints two rows per character and supplies the quiet zone.

The encoder uses QR Model 2 byte mode, medium error correction and mask
zero. During the port, an independent encoder checked each module for
TCP and iroh links across versions 6, 7, 8, 10, 12 and 14.
