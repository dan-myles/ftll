# Gallery comparison

The 170 gallery pages use the same point sizes and Retina scale as the Rust
gallery. Each score is the mean absolute difference in the three encoded RGB
channels over the entire image on a scale of 0 to 255. Lower is closer. The
first score in each pair is the initial Blood port at `85a61f407`. The second
includes the shared colour, type, layout and artwork changes. The measurements
compare stills. They do not measure interaction or motion.

Giving each image equal weight, the mean changed from 5.627 to
3.860. Across 340 pairs, 211 improved and 108 worsened
by more than 0.005. The remaining 21 changed by at most 0.005.
Averaging 8 by 8 pixel blocks before comparison reduces sensitivity to glyph
edges and individual dots. That mean changed from 4.446 to
2.735. See [PORT.md](PORT.md) for the remaining visual differences.

Four scores increased by more than one level. They cover the two themes of
`transcript/running/writing` and `transcript/markdown/streaming`. The new text
weight and line placement change the edges of nearly every glyph in those
small pictures. The writing indicator now uses the live colour, 20 pt row
and 8 pt paragraph gap. The largest improvements came from preserving the
particle grid during upload and matching the pane backgrounds.

| Page | Size | Dark before | Dark after | Light before | Light after |
| --- | --- | ---: | ---: | ---: | ---: |
| `pane/row/rest` | 560x240 | 1.111 | 1.379 | 1.020 | 1.299 |
| `pane/row/hover` | 560x240 | 2.697 | 1.340 | 1.221 | 1.268 |
| `pane/row/selected` | 560x240 | 2.733 | 1.460 | 1.730 | 1.388 |
| `pane/row/waiting` | 560x240 | 3.302 | 1.772 | 3.105 | 1.701 |
| `pane/row/running` | 560x240 | 2.764 | 1.617 | 2.579 | 1.522 |
| `pane/row/failed` | 560x240 | 1.184 | 1.421 | 1.091 | 1.337 |
| `pane/row/done` | 560x240 | 2.843 | 1.624 | 2.655 | 1.525 |
| `pane/row/offline` | 560x240 | 0.868 | 0.930 | 0.814 | 0.879 |
| `pane/row/focus` | 560x240 | 3.669 | 2.969 | 2.939 | 2.939 |
| `pane/row/renaming` | 560x240 | 4.269 | 3.976 | 3.602 | 4.045 |
| `pane/row/dragging` | 560x240 | 3.243 | 1.507 | 2.124 | 2.682 |
| `pane/count/rest` | 560x240 | 0.550 | 0.567 | 0.526 | 0.554 |
| `pane/sidebar/brand-header` | 560x760 | 9.175 | 4.664 | 8.470 | 4.666 |
| `pane/sidebar/brand-title-row` | 560x760 | 8.893 | 4.398 | 8.225 | 4.321 |
| `status/mark/on-base` | 560x240 | 1.018 | 1.140 | 0.922 | 1.056 |
| `status/mark/on-card` | 560x240 | 2.598 | 2.543 | 2.846 | 2.705 |
| `control/button/rest` | 560x240 | 1.929 | 1.884 | 2.174 | 2.078 |
| `control/button/hover` | 560x240 | 2.273 | 1.956 | 2.417 | 2.242 |
| `control/button/pressed` | 560x240 | 2.540 | 2.206 | 2.335 | 2.171 |
| `control/button/focus` | 560x240 | 4.159 | 3.936 | 3.995 | 4.318 |
| `control/button/disabled` | 560x240 | 1.967 | 1.923 | 1.659 | 1.562 |
| `control/button/busy` | 560x240 | 1.514 | 1.405 | 1.562 | 1.398 |
| `control/button/large` | 560x240 | 1.384 | 1.310 | 1.539 | 1.423 |
| `control/key-cap/rest` | 560x240 | 0.498 | 0.504 | 0.511 | 0.506 |
| `control/chip/rest` | 560x240 | 0.819 | 0.900 | 0.809 | 0.836 |
| `control/chip/hover` | 560x240 | 1.248 | 0.670 | 0.745 | 0.629 |
| `control/state/waiting` | 560x240 | 0.428 | 0.433 | 0.422 | 0.428 |
| `control/state/running` | 560x240 | 0.322 | 0.318 | 0.385 | 0.382 |
| `control/state/failed` | 560x240 | 0.185 | 0.163 | 0.201 | 0.177 |
| `control/state/done` | 560x240 | 0.133 | 0.124 | 0.142 | 0.132 |
| `control/tabs/first` | 560x240 | 1.046 | 0.944 | 0.998 | 0.903 |
| `control/tabs/middle` | 560x240 | 0.916 | 0.814 | 0.868 | 0.776 |
| `control/tabs/last` | 560x240 | 0.977 | 0.908 | 0.930 | 0.868 |
| `control/tabs/hover` | 560x240 | 1.772 | 1.138 | 1.097 | 1.072 |
| `control/tabs/focus` | 560x240 | 1.402 | 1.226 | 1.232 | 1.182 |
| `control/segmented/rest` | 560x240 | 0.842 | 1.043 | 0.885 | 0.948 |
| `control/switch/states` | 560x240 | 0.001 | 0.001 | 0.059 | 0.003 |
| `control/field/empty` | 560x240 | 0.764 | 0.917 | 0.824 | 1.142 |
| `control/field/filled` | 560x240 | 0.835 | 0.969 | 0.877 | 1.179 |
| `control/field/focus` | 560x240 | 3.548 | 3.162 | 2.754 | 3.455 |
| `control/field/invalid` | 560x240 | 3.762 | 3.933 | 4.115 | 4.392 |
| `pixel/ticks/rest` | 720x360 | 0.397 | 0.399 | 0.493 | 0.413 |
| `pixel/cursor/rest` | 720x360 | 0.116 | 0.117 | 0.137 | 0.131 |
| `pixel/label/sentence-case` | 720x360 | 1.558 | 1.608 | 1.520 | 1.573 |
| `pixel/label/decode` | 720x360 | 1.454 | 1.499 | 1.441 | 1.489 |
| `pixel/plan/rest` | 720x360 | 0.628 | 0.507 | 0.605 | 0.481 |
| `pixel/brand/mark` | 720x360 | 0.042 | 0.042 | 0.017 | 0.017 |
| `brand/identity` | 1440x900 | 0.446 | 0.446 | 0.420 | 0.420 |
| `brand/construct` | 1440x900 | 1.877 | 1.877 | 0.171 | 0.171 |
| `brand/network-devices` | 1440x900 | 0.066 | 0.066 | 0.028 | 0.028 |
| `brand/type` | 1440x900 | 0.618 | 0.659 | 0.656 | 0.700 |
| `brand/wind` | 1440x900 | 0.276 | 0.054 | 0.276 | 0.054 |
| `brand/storm` | 1440x900 | 4.994 | 0.580 | 4.994 | 0.580 |
| `brand/swirl` | 1440x900 | 9.424 | 0.507 | 9.424 | 0.507 |
| `brand/coalesce` | 1440x900 | 13.983 | 0.060 | 13.983 | 0.060 |
| `brand/launch` | 1440x900 | 16.283 | 0.342 | 16.283 | 0.342 |
| `brand/reduced` | 1440x900 | 16.283 | 0.342 | 16.283 | 0.342 |
| `logo/app-icon` | 1024x1024 | 10.761 | 7.948 | 10.761 | 7.948 |
| `logo/beta-icon` | 1024x1024 | 10.057 | 7.227 | 10.057 | 7.227 |
| `logo/wordmark` | 1200x400 | 2.612 | 2.566 | 2.601 | 2.562 |
| `logo/lower` | 1200x400 | 2.792 | 2.882 | 2.781 | 2.878 |
| `logo/italic-f` | 1200x400 | 2.360 | 2.357 | 2.348 | 2.351 |
| `logo/streaks` | 1200x400 | 2.318 | 2.380 | 2.360 | 2.431 |
| `logo/tile` | 1200x400 | 2.329 | 2.380 | 2.370 | 2.430 |
| `logo/pixel` | 1200x400 | 2.251 | 2.285 | 2.342 | 2.383 |
| `logo/pixel-trail` | 1200x400 | 2.453 | 2.469 | 2.532 | 2.554 |
| `logo/pixel-f` | 1200x400 | 2.595 | 2.660 | 2.623 | 2.696 |
| `dither/glyphs/rest` | 720x360 | 1.224 | 1.233 | 1.040 | 1.051 |
| `dither/mark/rest` | 720x360 | 5.861 | 5.903 | 5.868 | 5.909 |
| `dither/bars/machines` | 720x360 | 13.954 | 4.388 | 15.969 | 5.793 |
| `dither/progress/live` | 720x360 | 0.949 | 0.953 | 1.170 | 1.177 |
| `dither/thinking/live` | 720x360 | 0.532 | 0.562 | 0.545 | 0.618 |
| `dither/field/rest` | 720x360 | 3.228 | 3.240 | 2.205 | 2.219 |
| `dither/clip/rounded` | 720x360 | 3.893 | 4.424 | 4.220 | 4.828 |
| `dither/texture/full` | 720x360 | 11.802 | 6.476 | 11.545 | 6.773 |
| `dither/texture/quiet` | 720x360 | 10.135 | 5.378 | 9.762 | 5.945 |
| `dither/texture/off` | 720x360 | 10.194 | 6.511 | 11.533 | 8.276 |
| `dither/specimen` | 1200x760 | 10.753 | 10.736 | 9.817 | 9.815 |
| `transcript/user-message/rest` | 960x460 | 2.126 | 2.213 | 2.095 | 2.229 |
| `transcript/user-message/hover` | 960x460 | 2.624 | 2.599 | 2.593 | 2.605 |
| `transcript/user-message/editing` | 960x460 | 6.302 | 6.062 | 6.872 | 7.188 |
| `transcript/user-message/queued` | 960x460 | 1.747 | 1.789 | 1.767 | 1.832 |
| `transcript/markdown/settled` | 960x720 | 11.994 | 8.777 | 9.480 | 8.452 |
| `transcript/markdown/streaming` | 960x460 | 2.806 | 3.818 | 2.665 | 3.697 |
| `transcript/running/writing` | 960x460 | 1.089 | 3.873 | 1.122 | 3.762 |
| `transcript/tool-line/running` | 960x460 | 0.422 | 0.335 | 0.385 | 0.311 |
| `transcript/tool-line/done` | 960x460 | 0.486 | 0.410 | 0.446 | 0.379 |
| `transcript/tool-line/failed` | 960x460 | 0.400 | 0.295 | 0.369 | 0.275 |
| `transcript/tool-line/waiting` | 960x460 | 0.411 | 0.311 | 0.378 | 0.295 |
| `transcript/tool-line/collapsed` | 960x460 | 0.503 | 0.523 | 0.469 | 0.501 |
| `transcript/tool-line/expanded` | 960x460 | 2.510 | 2.602 | 2.312 | 2.407 |
| `dock/approval/waiting` | 960x460 | 3.101 | 2.459 | 3.293 | 2.555 |
| `dock/approval/focused` | 960x460 | 3.687 | 2.604 | 3.928 | 2.714 |
| `dock/approval/allowed` | 960x460 | 0.450 | 0.414 | 0.421 | 0.395 |
| `dock/approval/denied` | 960x460 | 0.447 | 0.373 | 0.420 | 0.357 |
| `dock/approval/expired` | 960x460 | 2.550 | 2.641 | 2.666 | 2.740 |
| `dock/approval/stacked` | 960x460 | 6.493 | 5.065 | 6.856 | 5.242 |
| `dock/question/waiting` | 960x460 | 4.507 | 4.641 | 5.077 | 5.401 |
| `dock/question/chosen` | 960x460 | 8.274 | 5.994 | 7.047 | 6.664 |
| `dock/question/answered` | 960x460 | 1.548 | 1.559 | 1.479 | 1.541 |
| `dock/composer/empty` | 960x460 | 1.432 | 1.043 | 1.705 | 1.290 |
| `dock/composer/typing` | 960x460 | 2.257 | 1.771 | 2.508 | 2.019 |
| `dock/composer/running` | 960x460 | 1.366 | 0.929 | 1.558 | 1.111 |
| `dock/composer/disabled` | 960x460 | 2.015 | 1.827 | 2.211 | 2.175 |
| `dock/composer/attachments` | 960x460 | 1.845 | 1.316 | 2.104 | 1.649 |
| `dock/composer/queued` | 960x460 | 2.256 | 1.702 | 2.507 | 1.999 |
| `dock/composer/drag-over` | 960x460 | 4.729 | 1.329 | 1.902 | 0.636 |
| `fleet/decision/table` | 960x460 | 11.241 | 7.238 | 10.294 | 10.379 |
| `fleet/decision/rest` | 960x460 | 1.479 | 1.414 | 1.730 | 1.673 |
| `fleet/decision/focused` | 960x460 | 5.340 | 3.453 | 4.724 | 4.315 |
| `fleet/decision/answering` | 960x460 | 5.081 | 3.153 | 4.387 | 3.956 |
| `fleet/decision/answered` | 960x460 | 1.502 | 1.574 | 1.451 | 1.540 |
| `fleet/machine/online` | 720x360 | 3.003 | 0.788 | 2.966 | 0.993 |
| `fleet/machine/busy` | 720x360 | 5.528 | 2.075 | 7.400 | 2.868 |
| `fleet/machine/offline` | 720x360 | 1.980 | 0.726 | 1.635 | 0.892 |
| `fleet/machine/mismatch` | 720x360 | 3.524 | 1.760 | 3.450 | 1.955 |
| `fleet/machine/pairing` | 720x360 | 11.923 | 2.134 | 11.713 | 2.368 |
| `board/card/rest` | 560x240 | 0.917 | 1.180 | 1.048 | 1.301 |
| `board/card/hover` | 560x240 | 0.870 | 1.682 | 1.001 | 1.246 |
| `board/card/waiting` | 560x240 | 1.639 | 2.153 | 1.805 | 2.437 |
| `board/card/done` | 560x240 | 0.772 | 0.944 | 0.901 | 1.042 |
| `board/card/dragging` | 560x240 | 0.977 | 1.091 | 1.182 | 1.261 |
| `board/lane/drop-target` | 720x360 | 6.350 | 4.093 | 4.495 | 4.602 |
| `float/palette/open` | 1440x900 | 15.320 | 8.737 | 17.386 | 8.474 |
| `float/palette/filtered` | 1440x900 | 15.828 | 9.151 | 19.417 | 8.936 |
| `float/palette/empty` | 1440x900 | 15.418 | 9.067 | 19.294 | 8.829 |
| `float/menu/open` | 1440x900 | 19.684 | 11.006 | 17.881 | 10.825 |
| `float/menu/nested` | 1440x900 | 19.773 | 10.974 | 18.329 | 10.853 |
| `float/dialog/rest` | 1440x900 | 16.240 | 9.416 | 20.083 | 9.289 |
| `float/dialog/destructive` | 1440x900 | 16.021 | 9.231 | 19.843 | 9.086 |
| `float/toast/info` | 1440x900 | 19.887 | 11.132 | 17.888 | 10.891 |
| `float/toast/error` | 1440x900 | 20.257 | 11.259 | 18.252 | 11.027 |
| `float/toast/decision` | 1440x900 | 19.998 | 11.246 | 18.005 | 11.014 |
| `empty/state/needs-you` | 1200x760 | 5.399 | 5.330 | 5.650 | 5.601 |
| `empty/state/threads` | 720x360 | 4.010 | 4.217 | 3.829 | 4.036 |
| `kit/markdown/document` | 960x720 | 11.994 | 8.777 | 9.480 | 8.452 |
| `kit/code/rust` | 960x720 | 1.519 | 1.468 | 1.435 | 1.293 |
| `kit/diff/unified` | 960x720 | 8.831 | 5.244 | 9.816 | 4.781 |
| `kit/menu/open` | 960x460 | 3.225 | 3.093 | 2.899 | 2.821 |
| `kit/popover/open` | 960x460 | 3.101 | 3.131 | 3.231 | 3.285 |
| `kit/dialog/open` | 960x460 | 3.304 | 3.695 | 15.325 | 4.692 |
| `kit/select/open` | 960x460 | 3.027 | 3.027 | 3.027 | 3.027 |
| `kit/text-input/states` | 960x460 | 3.686 | 3.761 | 4.039 | 4.173 |
| `kit/button/variants` | 960x460 | 0.545 | 0.704 | 0.845 | 0.995 |
| `screen/fleet` | 1440x900 | 11.893 | 9.541 | 13.217 | 11.405 |
| `screen/fleet-presence` | 1440x900 | 11.840 | 8.991 | 12.920 | 10.590 |
| `screen/fleet-brand-title-row` | 1440x900 | 11.801 | 9.454 | 13.136 | 11.291 |
| `screen/needs` | 1440x900 | 11.908 | 10.331 | 11.276 | 9.978 |
| `screen/empty` | 1440x900 | 7.040 | 5.561 | 7.136 | 5.730 |
| `screen/thread` | 1440x900 | 16.883 | 10.439 | 17.620 | 10.211 |
| `screen/thread-presence` | 1440x900 | 16.119 | 11.092 | 16.837 | 10.826 |
| `screen/thread-narrow` | 1000x760 | 17.188 | 10.128 | 16.884 | 10.096 |
| `screen/thread-narrow-panel` | 1000x760 | 16.155 | 14.021 | 15.827 | 10.688 |
| `screen/captain` | 1440x900 | 15.015 | 11.244 | 14.799 | 11.157 |
| `screen/project` | 1440x900 | 9.135 | 7.569 | 8.729 | 7.495 |
| `screen/settings` | 1440x900 | 9.619 | 7.861 | 8.950 | 7.632 |
| `screen/palette` | 1440x900 | 15.219 | 8.330 | 17.249 | 8.044 |
| `onboarding/hero` | 1440x900 | 7.502 | 6.926 | 7.405 | 7.146 |
| `onboarding/providers` | 1440x900 | 9.889 | 9.935 | 10.621 | 10.728 |
| `onboarding/installing` | 1440x900 | 6.362 | 6.440 | 6.878 | 6.968 |
| `onboarding/answered` | 1440x900 | 7.696 | 7.989 | 8.203 | 8.494 |
| `perf/thread-streaming` | 1440x900 | 20.324 | 11.773 | 18.249 | 11.505 |
| `perf/idle` | 1440x900 | 9.135 | 7.569 | 8.729 | 7.495 |
| `perf/hero-reveal` | 1440x900 | 7.502 | 6.926 | 7.405 | 7.146 |
| `perf/live` | 1440x900 | 6.362 | 6.440 | 6.878 | 6.968 |
| `motion/palette/open` | 1440x900 | 19.699 | 10.990 | 17.655 | 10.743 |
| `motion/approval/arrive` | 1440x900 | 21.422 | 13.042 | 19.206 | 12.642 |
| `motion/ticks/move` | 1440x900 | 11.893 | 9.541 | 13.217 | 11.405 |
| `motion/label/decode` | 1440x900 | 11.908 | 10.331 | 11.276 | 9.978 |
| `motion/onboarding/next` | 1440x900 | 7.502 | 6.926 | 7.405 | 7.146 |
