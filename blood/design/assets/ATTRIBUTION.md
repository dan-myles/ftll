# Asset attribution

## Fonts

All five variable fonts ship unmodified under the SIL Open Font License 1.1.

- [Geist and Geist Mono](https://github.com/vercel/geist-font), copyright 2024 The Geist Project Authors. See `fonts/geist-OFL.txt`.
- [Geist Pixel](https://github.com/vercel/geist-font), copyright 2026 The Geist Project Authors. See `fonts/geist-OFL.txt`.
- [Space Grotesk](https://github.com/google/fonts/tree/main/ofl/spacegrotesk), copyright 2020 The Space Grotesk Project Authors. See `fonts/spacegrotesk-OFL.txt`.
- [JetBrains Mono](https://github.com/google/fonts/tree/main/ofl/jetbrainsmono), copyright 2020 The JetBrains Mono Project Authors. See `fonts/jetbrainsmono-OFL.txt`.

The original phase portrait in `station/phase.png` is a monochrome drawing made for FTLL.

## The backdrop dither

`theme::photo` ports Monocode's colour Bayer dither and its Haze fade (github.com/hardbeat920/monocode,
`dither.ts` and the desktop's `newThreadBackgroundEffects.worker.ts`), MIT licence.

## Backdrop photographs (`backdrop/*.png`)

Cropped and scaled to block resolution by `scripts/backdrop-photo.py`, then dithered at runtime.
The user picked them from a contact sheet of six.

"Sunion Sunset" by rumer279 (https://www.flickr.com/photos/7960713@N05) is licensed under CC BY 2.0
(https://creativecommons.org/licenses/by/2.0/). It is cropped, scaled and printed in colour dots.

| File | Subject | Credit | Source | Licence |
|---|---|---|---|---|
| `backdrop/pillars.png` | The Pillars of Creation, NIRCam (2022) | NASA, ESA, CSA, STScI; image processing Joseph DePasquale, Anton M. Koekemoer, Alyssa Pagan (STScI) | [Wikimedia Commons](https://commons.wikimedia.org/wiki/File:Pillars_of_Creation_(NIRCam_Image).jpg) | Public domain (NASA) |
| `backdrop/sounion-sunset.png` | The Temple of Poseidon, Sounion, at sunset (2008) | rumer279 (Flickr) | [Wikimedia Commons](https://commons.wikimedia.org/wiki/File:Sunion_Sunset.jpg) | CC BY 2.0 |

## Provider marks

The Claude and Antigravity PNGs and the GitHub Copilot, OpenAI, OpenCode and Poe paths come from
[LobeHub’s icons](https://github.com/lobehub/lobe-icons/tree/master/packages/static-svg/icons).
See the [MIT licence](providers/LICENSE). Trademarks belong to their respective owners.
