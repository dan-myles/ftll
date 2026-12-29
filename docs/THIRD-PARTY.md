# Third-party notices

FTLL's own code has no licence: all rights reserved. The third-party work it ships or builds
on keeps its own licence, listed here.

## Fonts

The native app bundles Geist, Geist Mono and Geist Pixel variable fonts from
[Vercel's Geist release](https://github.com/vercel/geist-font/tree/d07fbc10040381664adb11ca590ba9402ee1914c/fonts).
The wordmark uses Space Grotesk outlines. Exported visuals still use Space Grotesk and JetBrains
Mono, and the website ships Latin subsets of those two as WOFF2.

All five fonts use the [SIL Open Font License 1.1](https://openfontlicense.org). The licences
sit beside the fonts in `blood/design/assets/fonts/` and the web subsets in
`web/apps/site/public/fonts/`.

| Font | Copyright | Licence file |
| --- | --- | --- |
| Geist and Geist Mono | 2024 The Geist Project Authors | `geist-OFL.txt` |
| Geist Pixel | 2026 The Geist Project Authors | `geist-OFL.txt` |
| [Space Grotesk](https://github.com/google/fonts/tree/main/ofl/spacegrotesk) | 2020 The Space Grotesk Project Authors | `spacegrotesk-OFL.txt` |
| [JetBrains Mono](https://github.com/google/fonts/tree/main/ofl/jetbrainsmono) | 2020 The JetBrains Mono Project Authors | `jetbrainsmono-OFL.txt` |

## Photographs

The optional backdrop photographs are cropped, scaled and printed in colour dots at runtime.

| File | Credit | Source | Licence |
| --- | --- | --- | --- |
| `backdrop/pillars.png` | The Pillars of Creation, NIRCam (2022): NASA, ESA, CSA, STScI; image processing Joseph DePasquale, Anton M. Koekemoer, Alyssa Pagan (STScI) | [Wikimedia Commons](https://commons.wikimedia.org/wiki/File:Pillars_of_Creation_(NIRCam_Image).jpg) | Public domain (NASA) |
| `backdrop/sounion-sunset.png` | "Sunion Sunset" by [rumer279](https://www.flickr.com/photos/7960713@N05) | [Wikimedia Commons](https://commons.wikimedia.org/wiki/File:Sunion_Sunset.jpg) | [CC BY 2.0](https://creativecommons.org/licenses/by/2.0/) |

## Code

- **The backdrop dither** ports Monocode's colour Bayer dither and its fade
  ([github.com/hardbeat920/monocode](https://github.com/hardbeat920/monocode)), MIT licence.
- [OpenSSL](../blood/link/vendor/LICENSE.txt) provides TLS and QUIC.
- [libsodium](../blood/secrets/vendor/LICENSE) protects vault data and
  [verifies releases](../blood/release/vendor/LICENSE).
- [SQLite](https://sqlite.org/copyright.html) is in the public domain.
- [package.lock](../package.lock) records the Blood dependencies.

The design package's `assets/ATTRIBUTION.md` keeps the same credits next to the files.

## Tools FTLL can install for you

FTLL never installs these on its own. When you ask it to, it fetches them from their publishers
under their own terms: [OpenCode](https://github.com/anomalyco/opencode),
[Executor](https://github.com/anomalyco/executor) and [Simlock](https://www.npmjs.com/package/simlock).

## Provider marks

[LOBE ICONS](https://github.com/lobehub/lobe-icons) by LobeHub, copyright 2023.
The [MIT licence and copyright notice](../blood/design/assets/providers/LICENSE)
accompany the assets. The marks identify providers and remain trademarks of their owners.
