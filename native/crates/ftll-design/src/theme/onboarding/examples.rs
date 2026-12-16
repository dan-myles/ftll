//! The left half of each tour page is an example, independent of the user's fleet.
//! The diagrams share Paper's 910 × 900 coordinate system with the particle layers.
use super::*;
use crate::parts::{self, Lamp};
use crate::theme::{icon, provider};
use rune::Color;

pub(super) fn picture(th: &Theme, tour: Tour, mac: &str, scale: f32, strand: &impl Fn(Link) -> El) -> El {
    match tour {
        Tour::Commander => cascade(th, Diagram::Example(tour), mac, EXAMPLE_CONSTRUCT),
        Tour::Setup => setup(th, scale),
        Tour::Direct => direct(th, mac),
        Tour::Swarm | Tour::Chief => orchestration(th, tour == Tour::Chief),
        Tour::Routing => routing(th),
        Tour::Builds => builds(th),
        Tour::Issues => issues(th, scale),
        Tour::Devices => el().child(layer!("floating").absolute(24., 25.).size(865., 855.)),
        Tour::Scenes => scenes(th),
        Tour::Review => review(th, scale),
        Tour::Autopilot => autopilot(th, scale),
        Tour::Dreams => el()
            .child(brand::construct(th, 674.).absolute(118., 38.))
            .child(caption(
                th,
                455.,
                698.,
                "Nightly dream",
                "14 inputs · 3 revisions · 2 proposals",
                th.ink2,
            )),
        Tour::Sharing => sharing(th),
        Tour::Brief => brief(th, strand),
    }
}

fn name(th: &Theme, s: &str) -> El {
    text::line(th, s, brand::geist(18., 450., 24.)).color(th.ink)
}

fn data(th: &Theme, s: &str) -> El {
    text::line(th, s, brand::CODE).color(th.ink2)
}

fn note(th: &Theme, x: f32, y: f32, s: &str, color: Color) -> El {
    row()
        .absolute(x - 120., y)
        .w(240.)
        .justify_center()
        .child(text::line(th, s, DIAGRAM_DETAIL).color(color))
}

fn rule(th: &Theme) -> El {
    el().h(1.).w_full().fill(th.line)
}

// Keep the line icons on the app’s type scale as the illustration shrinks.
// In the smallest diagrams the labels stand alone.
fn symbol(icon: El, scale: f32) -> El {
    if scale < 0.6 {
        el()
    } else {
        icon.scale(scale.recip())
    }
}

fn setup(th: &Theme, scale: f32) -> El {
    let mut card = col().absolute(94., 320.).w(340.);
    for (title, detail, icon) in [
        (
            "Skills",
            "pr-review · pr-create",
            symbol(icon::icon(&icon::FILE_TEXT, th.ink2), scale),
        ),
        (
            "MCP servers",
            "Paper · GitHub",
            crate::parts::glyph(crate::parts::Glyph::Paperclip, th.ink2),
        ),
        (
            "Subscriptions",
            "Claude · Codex",
            row()
                .gap(4.)
                .children(provider::mark(th, "anthropic", 24.))
                .children(provider::mark(th, "codex", 24.)),
        ),
    ] {
        card = card
            .child(
                row()
                    .w_full()
                    .h(85.)
                    .center_y()
                    .gap(16.)
                    .child(icon)
                    .child(
                        col()
                            .grow(1.)
                            .gap(4.)
                            .child(name(th, title))
                            .child(data(th, detail)),
                    )
                    .child(crate::parts::glyph(crate::parts::Glyph::Check, th.live)),
            )
            .child(rule(th));
    }
    let mut art = el()
        .child(
            row()
                .absolute(82., 217.)
                .center_y()
                .gap(10.)
                .child(brand::construct(th, 82.))
                .child(
                    diagram_caption(th, EXAMPLE_CONSTRUCT, 240., th.ink)
                        .items_start()
                        .child(text::line(th, th.word("Construct"), DIAGRAM_DETAIL).color(th.live)),
                ),
        )
        .child(card);
    for (dev, y, title) in [
        (Device::Server, 240., "forge"),
        (Device::Studio, 449., "studio"),
        (Device::Vm, 658., "boat-1"),
    ] {
        art = art
            .child(dev.at(752., y, 66.))
            .child(diagram_caption(th, title, 120., th.ink).absolute(692., y + 39.));
    }
    art
}

fn direct(th: &Theme, mac: &str) -> El {
    let blue = brand::palette(th).chart_3;
    el().child(Device::Mac.at(157., 413., 88.))
        .child(brand::construct(th, 200.).absolute(350., 312.))
        .child(Device::Server.at(744., 413., 76.))
        .child(caption(th, 158., 460., mac, th.word("Viewer"), th.ink2))
        .child(construct_caption(th, 450., 512., EXAMPLE_CONSTRUCT))
        .child(caption(th, 744., 460., "forge", th.word("Build host"), th.ink2))
        .child(
            text::line(th, "Direct · 32 ms", DIAGRAM_DETAIL)
                .color(th.live)
                .absolute(239., 374.),
        )
        .child(
            text::line(th, "Direct · 8 ms", DIAGRAM_DETAIL)
                .color(th.live)
                .absolute(575., 374.),
        )
        .child(
            text::line(th, "Relay fallback", DIAGRAM_DETAIL)
                .color(blue)
                .absolute(226., 634.),
        )
}

fn ios() -> El {
    layer!("ios")
}

fn orchestration(th: &Theme, decision: bool) -> El {
    let p = brand::palette(th);
    // The decision is a return path through the same workers. Keep their
    // icons and names at full strength as the new annotation appears.
    let overlay = el().absolute(0., 0.).size(910., 900.);
    let overlay = if decision {
        overlay
            .key("tour-decision")
            .child(note(th, 284., 130., "Inbox · 1 decision", p.signal))
            .child(note(th, 281., 203., "Sign in", th.live))
            .child(note(th, 134., 322., "GitHub sign-in", p.signal))
    } else {
        overlay
            .key("tour-task")
            .child(note(th, 282., 155., "Prepare a release", th.live))
    };
    let mut art = el()
        .child(motion::screen(overlay))
        .child(Device::Mac.at(147., 191., 68.))
        .child(diagram_caption(th, "You", 190., th.ink).absolute(52., 232.))
        .child(brand::construct(th, 148.).absolute(381., 100.))
        .child(construct_caption(th, 455., 252., EXAMPLE_CONSTRUCT))
        .child(Device::Terminal.at(244., 444., 64.))
        .child(ios().absolute(640., 420.).size(52., 52.))
        .child(caption(th, 244., 482., "Desktop swarm", "Orchestrator", th.ink2))
        .child(caption(th, 666., 482., "iOS swarm", "Orchestrator", th.ink2));
    for (x, id, task) in [
        (156., "anthropic", "Open PR"),
        (332., "openai", "Run tests"),
        (578., "google-antigravity", "Build iOS"),
        (754., "opencode", "Check UI"),
    ] {
        let (lamp, color, status) = if decision && id == "anthropic" {
            (Lamp::Signal, p.signal, "GitHub login")
        } else {
            (Lamp::Live, th.live, "Running")
        };
        art = art
            .children(provider::mark(th, id, 38.).map(|icon| icon.absolute(x - 19., 664.)))
            .child(
                diagram_caption(th, task, 156., th.ink)
                    .absolute(x - 78., 711.)
                    .child(
                        row()
                            .center_y()
                            .gap(6.)
                            .child(parts::lamp(th, lamp, 7.))
                            .child(text::line(th, status, DIAGRAM_DETAIL).color(color)),
                    ),
            );
    }
    art
}

fn routing(th: &Theme) -> El {
    let p = brand::palette(th);
    let mut art = el()
        .child(brand::construct(th, 172.).absolute(369., 297.))
        .child(construct_caption(th, 455., 457., EXAMPLE_CONSTRUCT));
    for (x, y, size, title, task, color, image) in [
        (260., 121., 56., "Chat", "", th.ink2, layer!("chat")),
        (650., 121., 56., "FTLL MCP", "", th.ink2, layer!("mcp")),
        (
            190.,
            648.,
            56.,
            "Website swarm",
            "Update pricing",
            p.chart_3,
            layer!("website"),
        ),
        (455., 654., 50., "iOS swarm", "Add offline mode", p.signal, ios()),
        (
            720.,
            648.,
            56.,
            "API swarm",
            "Retry failed webhooks",
            th.live,
            layer!("api"),
        ),
    ] {
        art = art
            .child(image.absolute(x - size / 2., y).size(size, size))
            .child(caption(th, x, y + size + 6., title, task, color));
    }
    art
}

fn entry(th: &Theme, title: &str, right: &str) -> El {
    row()
        .w_full()
        .center_y()
        .gap(14.)
        .child(el().size(8., 8.).fill(th.live))
        .child(text::line(th, title, brand::BODY).color(th.ink))
        .child(el().grow(1.))
        .child(data(th, right))
}

fn sheet(x: f32, y: f32) -> El {
    col().absolute(x, y).w(910. - 2. * x).gap(18.)
}

fn builds(th: &Theme) -> El {
    let mut bar = row().gap(3.);
    for i in 0..52 {
        bar = bar.child(
            el().size(9., 12.)
                .fill(if i < 39 { th.live } else { th.line_strong }),
        );
    }
    let mut log = col()
        .w_full()
        .px(22.)
        .py(22.)
        .gap(4.)
        .fill(th.well)
        .radius(brand::RADIUS_CARD)
        .border(1., th.line);
    for (line, color) in [
        ("$ cargo build --release", th.ink2),
        ("Compiling ftll-ui v0.1.0", th.ink),
        ("Compiling ftll-desktop v0.1.0", th.ink),
        ("Linking ftll-desktop…", th.live),
    ] {
        log = log.child(data(th, line).color(color));
    }
    el().child(Device::Server.at(170.5, 274., 61.)).child(
        sheet(140., 242.)
            .child(
                row()
                    .w_full()
                    .h(64.)
                    .pl(72.)
                    .center_y()
                    .child(
                        diagram_caption(th, "forge", 240., th.ink)
                            .grow(1.)
                            .items_start()
                            .child(text::line(th, "Build host · 2 slots", DIAGRAM_DETAIL).color(th.ink2)),
                    )
                    .child(data(th, "Online").color(th.live)),
            )
            .child(rule(th))
            .child(entry(th, "Desktop · macOS arm64", "02:14"))
            .child(bar.mt(20.))
            .child(log)
            .child(rule(th))
            .child(entry(th, "Linux · x86_64", "Passed 01:48")),
    )
}

fn issues(th: &Theme, scale: f32) -> El {
    let mut list = sheet(140., 201.)
        .child(
            row()
                .center_y()
                .gap(12.)
                .child(symbol(icon::icon(&icon::FILES, th.ink2), scale))
                .child(text::line(th, "Agent issues", brand::TITLE).color(th.ink))
                .child(el().grow(1.))
                .child(data(th, "ftll")),
        )
        .child(rule(th))
        .child(
            row()
                .center_y()
                .gap(12.)
                .child(el().size(9., 9.).border(2., brand::palette(th).signal))
                .child(
                    col()
                        .grow(1.)
                        .child(name(th, "CI rebuilds every package"))
                        .child(data(th, "Reported by the build agent on forge")),
                )
                .child(data(th, "#14")),
        )
        .child(
            text::line(
                th,
                "A change in one package invalidates the whole workspace cache.",
                brand::BODY,
            )
            .color(th.ink)
            .mt(18.),
        );
    for (title, time) in [
        ("Issue filed", "10:12 AM"),
        ("Build swarm started a task", "10:13 AM"),
        ("Isolated the package cache", "10:19 AM"),
        ("Reran the build", "10:23 AM"),
    ] {
        list = list.child(rule(th)).child(entry(th, title, time));
    }
    el().child(
        list.child(
            row()
                .w_full()
                .center_y()
                .gap(14.)
                .mt(12.)
                .child(data(th, "Build time"))
                .child(el().grow(1.))
                .child(text::line(th, "18m 04s", brand::mono(20., 400., 28.)).color(th.ink2))
                .child(crate::parts::glyph(crate::parts::Glyph::Chevron, th.ink2))
                .child(text::line(th, "3m 12s", brand::mono(20., 400., 28.)).color(th.live)),
        ),
    )
}

fn scenes(th: &Theme) -> El {
    let last = layer!("beacon-6");
    let mut frames = row().absolute(161., 606.).gap(12.);
    for (i, frame) in [
        layer!("beacon-1"),
        layer!("beacon-2"),
        layer!("beacon-3"),
        layer!("beacon-4"),
        layer!("beacon-5"),
        last.clone(),
    ]
    .into_iter()
    .enumerate()
    {
        frames = frames.child(
            el().size(88., 88.)
                .radius(brand::RADIUS_CARD)
                .border(1., if i == 5 { th.ink } else { th.line })
                .center()
                .child(frame.size(78., 78.)),
        );
    }
    el().child(last.absolute(246., 172.).size(418., 418.))
        .child(frames)
        .child(
            row()
                .absolute(335., 710.)
                .w(240.)
                .justify_center()
                .child(data(th, "Lighthouse / Take 6 of 6")),
        )
}

/// A sample pull request. Even the switch is part of the illustration.
fn autopilot(th: &Theme, scale: f32) -> El {
    let small = brand::mono(12., 400., 18.);
    let body = brand::geist(14., 400., 21.);
    let key = |label| {
        row()
            .h(30.)
            .px(12.)
            .center_y()
            .radius(brand::RADIUS_CARD)
            .border(1., th.line_strong)
            .child(text::line(th, label, brand::geist(13., 500., 20.)).color(th.ink))
    };
    let mut example = sheet(140., 230.)
        .gap(20.)
        .inert()
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.)
                .child(symbol(
                    rune::icon(&icon::GIT_BRANCH, icon::RAIL).color(th.ink2),
                    scale,
                ))
                .child(
                    text::line(
                        th,
                        "Fix the reconnect loop",
                        brand::geist(25., 480., 37.).tracking(-0.7),
                    )
                    .color(th.ink),
                )
                .child(el().grow(1.))
                .child(text::line(th, "#128", brand::mono(16., 400., 24.)).color(th.ink2)),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.)
                .child(parts::lamp(th, Lamp::Live, 7.))
                .child(text::line(th, "Autopilot is working", brand::geist(13., 400., 20.)).color(th.ink2))
                .child(el().grow(1.))
                .child(key("Pause"))
                .child(key("Settings"))
                .child(
                    parts::switch(th, "example-ap-switch", true)
                        .role("presentation")
                        .focusable(false),
                ),
        );
    for (state, what, when) in [
        (Lamp::Live, "Fixed the failing test", "10:12 AM"),
        (Lamp::Live, "Addressed two review comments", "10:16 AM"),
        (Lamp::Live, "Rebased onto main", "10:18 AM"),
        (Lamp::Signal, "Running checks again", "7 of 8"),
    ] {
        example = example.child(
            row()
                .w_full()
                .h(47.)
                .center_y()
                .gap(10.)
                .border_sides(crate::theme::glass::TOP, th.line)
                .child(parts::lamp(th, state, 7.))
                .child(text::line(th, what, body).color(th.ink))
                .child(el().grow(1.))
                .child(text::line(th, when, small).color(th.ink2)),
        );
    }
    el().child(
        example.child(
            row()
                .w_full()
                .h(64.)
                .center_y()
                .gap(12.)
                .border_sides(crate::theme::glass::TOP, th.line)
                .child(symbol(icon::icon(&icon::CLOCK, th.ink2), scale))
                .child(text::line(th, "Next up", body).color(th.ink2))
                .child(text::line(th, "Ready for your review", brand::geist(16., 490., 24.)).color(th.ink))
                .child(el().grow(1.))
                .child(
                    row()
                        .px(8.)
                        .py(3.)
                        .border(1., th.line)
                        .radius(brand::RADIUS_CARD)
                        .child(text::line(th, "Auto-merge off", small).color(th.ink2)),
                ),
        ),
    )
}

fn review(th: &Theme, scale: f32) -> El {
    let p = brand::palette(th);
    let mut diff = col()
        .w_full()
        .border(1., th.line)
        .radius(brand::RADIUS_CARD)
        .child(
            row()
                .h(44.)
                .px(18.)
                .gap(12.)
                .center_y()
                .child(symbol(icon::small(&icon::FILE_TEXT, th.ink2), scale))
                .child(data(th, "git/panel.rs").color(th.ink))
                .child(el().grow(1.))
                .child(data(th, "+2").color(th.live))
                .child(data(th, "-1").color(p.destructive)),
        )
        .child(rule(th));
    for (i, code) in [
        "  // Restore both panes together",
        "  fn restore_anchor(view: &mut Diff) {",
        "      let line = view.cursor.line();",
        "      let top = view.first_visible();",
        "",
        "-     view.left.scroll_to(top);",
        "+     let anchor = top.min(line);",
        "+     view.scroll_to(anchor);",
        "      view.refresh()",
        "  }",
    ]
    .into_iter()
    .enumerate()
    {
        let color = match i {
            0 => th.ink2,
            1 => p.chart_3,
            5 => p.destructive,
            6 | 7 => th.live,
            _ => th.ink,
        };
        let line = row()
            .w_full()
            .h(25.)
            .center_y()
            .px(18.)
            .gap(16.)
            .child(data(th, &(121 + i).to_string()))
            .child(data(th, code).color(color));
        diff = diff.child(if (5..=7).contains(&i) {
            line.fill(color.alpha(0.08))
        } else {
            line
        });
    }
    el().child(
        sheet(137., 214.)
            .child(
                row()
                    .center_y()
                    .gap(12.)
                    .child(symbol(icon::icon(&icon::GIT_BRANCH, th.ink2), scale))
                    .child(text::line(th, "Keep the active line in view", brand::TITLE).color(th.ink))
                    .child(el().grow(1.))
                    .child(data(th, "#92")),
            )
            .child(diff)
            .child(rule(th))
            .child(entry(th, "All checks passed", "8 / 8"))
            .child(
                row()
                    .mt(20.)
                    .center_y()
                    .gap(10.)
                    .child(symbol(icon::small(&icon::FILE_TEXT, th.ink2), scale))
                    .child(text::line(th, "One comment on line 127", brand::BODY).color(th.ink))
                    .child(el().grow(1.))
                    .child(data(th, "ana · 4m")),
            ),
    )
}

fn sharing(th: &Theme) -> El {
    el().child(brand::construct(th, 205.).absolute(109., 191.))
        .child(brand::maya(th, 205.).absolute(596., 191.))
        .child(construct_caption(th, 211., 390., EXAMPLE_CONSTRUCT))
        .child(caption(
            th,
            699.,
            390.,
            "Maya’s construct",
            "Shared with you",
            th.ink2,
        ))
        .child(
            sheet(164., 500.)
                .child(rule(th))
                .child(
                    col()
                        .gap(8.)
                        .child(data(th, "You"))
                        .child(name(th, "Is the new build ready to try?")),
                )
                .child(
                    col()
                        .gap(8.)
                        .child(data(th, "Maya’s construct").color(th.live))
                        .child(name(
                            th,
                            "Yes. The Mac build passed all 28 checks. I can send you the link.",
                        )),
                ),
        )
}

fn draft_diagram(strand: &impl Fn(Link) -> El, sync: bool) -> El {
    let mut strip = el().size(276., 64.).child(Device::Mac.at(28., 32., 56.));
    if sync {
        for x in [56., 166.] {
            strip = strip.child(
                strand(Link::Sync)
                    .key(format!("draft-sync-{x}"))
                    .absolute(x, 20.)
                    .size(54., 24.),
            );
        }
        strip
            .child(Device::Server.at(138., 32., 56.))
            .child(Device::Studio.at(248., 32., 56.))
    } else {
        strip.child(strand(Link::Local).absolute(56., 6.).size(72., 52.))
    }
}

/// The two alternatives illustrate a decision from the morning brief. Neither is an action.
fn brief(th: &Theme, strand: &impl Fn(Link) -> El) -> El {
    let question = "Should offline drafts sync when users reconnect?";
    let context = "Drafts now survive a restart, even without a connection.";
    let options = [
        (
            "Keep drafts on this device",
            "Drafts stay private on the device. Lose it and the drafts are gone.",
            draft_diagram(strand, false),
        ),
        (
            "Sync across devices",
            "Users can switch devices, but the server gets a copy of every draft.",
            draft_diagram(strand, true),
        ),
    ];
    let recommendation = "I recommend keeping drafts on the device.";
    let why_human = "Sync would send private drafts to our servers before users hit Send. You decide whether that should happen by default.";
    let mut card = sheet(155., 154.)
        .child(
            row().center_y().gap(10.).child(brand::construct(th, 128.)).child(
                col()
                    .gap(8.)
                    .child(text::line(th, "While you were away", text::DISPLAY).color(th.ink))
                    .child(lead(th, "Since yesterday at 5:30 PM")),
            ),
        )
        .child(rule(th))
        .child(
            col()
                .gap(8.)
                .child(data(th, "Needs your call").color(brand::palette(th).signal))
                .child(text::line(th, question, brand::TITLE).color(th.ink))
                .child(lead(th, context)),
        );
    for (title, consequence, diagram) in options {
        card = card.child(rule(th)).child(
            row().w_full().gap(28.).center_y().child(diagram).child(
                col()
                    .w(296.)
                    .gap(4.)
                    .child(name(th, title))
                    .child(lead(th, consequence)),
            ),
        );
    }
    el().child(
        card.child(rule(th)).child(
            col()
                .gap(6.)
                .child(name(th, recommendation))
                .child(lead(th, why_human)),
        ),
    )
}
