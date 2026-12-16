//! The left half of each tour page is an example, independent of the user's fleet.
//! The diagrams share Paper's 910 × 900 coordinate system with the particle layers.
use super::*;
use crate::theme::{icon, provider};
use rune::Color;

pub(super) fn picture(th: &Theme, tour: Tour, mac: &str, scale: f32) -> El {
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
            .child(label(
                th,
                455.,
                700.,
                "Nightly dream",
                "14 inputs · 3 revisions · 2 proposals",
            )),
        Tour::Sharing => sharing(th),
        Tour::Brief => brief(th),
    }
}

fn name(th: &Theme, s: &str) -> El {
    text::line(th, s, brand::geist(18., 450., 24.)).color(th.ink)
}

fn data(th: &Theme, s: &str) -> El {
    text::line(th, s, brand::CODE).color(th.ink2)
}

fn label(th: &Theme, x: f32, y: f32, title: &str, sub: &str) -> El {
    col()
        .absolute(x - 170., y)
        .w(340.)
        .gap(4.)
        .items_center()
        .child(name(th, title))
        .children((!sub.is_empty()).then(|| data(th, sub)))
}

fn note(th: &Theme, x: f32, y: f32, s: &str, color: Color) -> El {
    row()
        .absolute(x - 120., y)
        .w(240.)
        .justify_center()
        .child(data(th, s).color(color))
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
    let mut card = col().absolute(94., 214.).w(340.).child(
        row().h(106.).pl(80.).center_y().child(
            col()
                .gap(6.)
                .child(text::line(th, EXAMPLE_CONSTRUCT, brand::TITLE).color(th.ink))
                .child(data(th, "Construct")),
        ),
    );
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
    let routes=Shape::new()
        .stroke_svg("M466 449H718 M578 449Q600 449 600 427V262Q600 240 622 240H718 M578 449Q600 449 600 471V636Q600 658 622 658H718",1.5,LineCap::Round,th.ink2)
        .stroke_svg("M653 240H667 M626 449H640 M672 658H686",3.,LineCap::Round,th.live);
    let mut art = el()
        .child(paths(routes))
        .child(brand::construct(th, 82.).absolute(82., 217.))
        .child(card);
    for (dev, y, title) in [
        (Device::Server, 240., "forge"),
        (Device::Studio, 449., "studio"),
        (Device::Vm, 658., "boat-1"),
    ] {
        art = art
            .child(dev.at(752., y, 66.))
            .child(note(th, 752., y + 39., title, th.ink));
    }
    art
}

fn direct(th: &Theme, mac: &str) -> El {
    let blue = brand::palette(th).chart_3;
    let lines = Shape::new()
        .stroke_svg(
            "M210 413H350 M292 409L300 413L292 417 M552 413H692 M614 409L622 413L614 417",
            1.8,
            LineCap::Round,
            th.live,
        )
        .stroke_svg(
            "M190 528C235 654 376 647 419 563",
            1.,
            LineCap::Round,
            blue.alpha(0.65),
        );
    el().child(paths(lines))
        .child(Device::Mac.at(157., 413., 88.))
        .child(brand::construct(th, 200.).absolute(350., 312.))
        .child(Device::Server.at(744., 413., 76.))
        .child(label(th, 157., 472., mac, "Viewer"))
        .child(label(th, 450., 512., EXAMPLE_CONSTRUCT, "Construct"))
        .child(label(th, 744., 472., "forge", "Build host"))
        .child(note(th, 294., 357., "Direct · 32 ms", th.live))
        .child(note(th, 626., 357., "Direct · 8 ms", th.live))
        .child(note(th, 280., 632., "Relay fallback", blue))
}

fn orchestration(th: &Theme, decision: bool) -> El {
    let p = brand::palette(th);
    let lines=Shape::new()
        .stroke_svg("M192 191H373 M366 186L373 191L366 196",1.5,LineCap::Round,th.live)
        .stroke_svg("M435 311C435 358 244 356 244 404 M240 399L244 404L248 399 M236 548C236 597 156 594 156 644 M152 639L156 644L160 639 M252 548C252 597 332 594 332 644 M328 639L332 644L336 639",1.5,LineCap::Round,p.chart_3)
        .stroke_svg("M475 311C475 358 666 356 666 404 M662 399L666 404L670 399 M658 548C658 597 578 594 578 644 M574 639L578 644L582 639 M674 548C674 597 754 594 754 644 M750 639L754 644L758 639",1.5,LineCap::Round,th.live);
    // The decision is a return path through the same workers. Keep their
    // icons and names at full strength as the new annotation appears.
    let overlay = el().absolute(0., 0.).size(910., 900.);
    let overlay = if decision {
        let back=Shape::new().stroke_svg("M145 644C145 554 103 567 103 501 Q103 445 159 445H204M197 440L204 445L197 450 M239 409C239 318 355 322 386 237M379 241L386 237L389 245 M376 169H193 M200 164L193 169L200 174",1.7,LineCap::Round,p.signal);
        overlay
            .key("tour-decision")
            .child(paths(back))
            .child(trail(layer!("chief-flow"), 1.))
            .child(note(th, 283., 130., "Inbox · 1 decision", p.signal))
            .child(note(th, 282., 202., "Sign in", th.live))
            .child(note(th, 151., 322., "GitHub sign-in", p.signal))
    } else {
        overlay
            .key("tour-task")
            .child(trail(layer!("swarms-flow"), 1.))
            .child(note(th, 282., 154., "Prepare a release", th.live))
    };
    let mut art = el()
        .child(paths(lines))
        .child(motion::screen(overlay))
        .child(Device::Mac.at(147., 191., 68.))
        .child(label(th, 147., 234., "You", ""))
        .child(brand::construct(th, 148.).absolute(381., 100.))
        .child(label(th, 454., 250., EXAMPLE_CONSTRUCT, "All projects"));
    for (x, title) in [(244., "Desktop swarm"), (666., "iOS swarm")] {
        art = art
            .child(Device::Terminal.at(x, 444., 64.))
            .child(label(th, x, 486., title, "Orchestrator"));
    }
    for (x, id, task) in [
        (156., "anthropic", "Open PR"),
        (332., "openai", "Run tests"),
        (578., "google-antigravity", "Build iOS"),
        (754., "opencode", "Check UI"),
    ] {
        let (color, status) = if decision && id == "anthropic" {
            (p.signal, "GitHub login")
        } else {
            (th.live, "Running")
        };
        art = art
            .children(provider::mark(th, id, 38.).map(|icon| icon.absolute(x - 19., 664.)))
            .child(label(th, x, 720., task, ""))
            .child(
                row()
                    .absolute(x - 86., 748.)
                    .w(172.)
                    .center()
                    .gap(8.)
                    .child(el().size(7., 7.).fill(color))
                    .child(data(th, status).color(color)),
            );
    }
    art
}

fn routing(th: &Theme) -> El {
    let p = brand::palette(th);
    let mut art = el()
        .child(trail(layer!("project-flow"), 1.))
        .child(brand::construct(th, 172.).absolute(369., 297.))
        .child(label(th, 455., 460., EXAMPLE_CONSTRUCT, ""));
    for (x, y, title, task, color, image) in [
        (260., 113., "Chat", "", p.chart_3, layer!("chat")),
        (650., 113., "FTLL MCP", "", th.live, layer!("mcp")),
        (
            190.,
            639.,
            "Website swarm",
            "Update pricing",
            p.chart_3,
            layer!("website"),
        ),
        (
            455.,
            639.,
            "iOS swarm",
            "Add offline mode",
            p.signal,
            layer!("ios"),
        ),
        (
            720.,
            639.,
            "API swarm",
            "Retry failed webhooks",
            th.live,
            layer!("api"),
        ),
    ] {
        art = art.child(
            col()
                .absolute(x - 120., y)
                .w(240.)
                .items_center()
                .gap(5.)
                .child(image.image_filter(ImageFilter::Nearest).size(56., 56.))
                .child(name(th, title))
                .children((!task.is_empty()).then(|| data(th, task).color(color))),
        );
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
                        col()
                            .grow(1.)
                            .gap(4.)
                            .child(text::line(th, "forge", brand::TITLE).color(th.ink))
                            .child(data(th, "Build host · 2 slots")),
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
        .child(note(th, 455., 710., "Lighthouse / Take 6 of 6", th.ink2))
}

/// A sample pull request. Even the switch is part of the illustration.
fn autopilot(th: &Theme, scale: f32) -> El {
    use crate::parts::{self, Lamp};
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
    el().child(trail(layer!("maya-hive-braid-1"), 1.))
        .child(brand::construct(th, 205.).absolute(109., 191.))
        .child(brand::maya(th, 205.).absolute(596., 191.))
        .child(label(th, 210., 392., EXAMPLE_CONSTRUCT, ""))
        .child(label(th, 699., 392., "Maya’s construct", ""))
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

fn draft_diagram(th: &Theme, sync: bool) -> El {
    let mut strip = el().size(276., 64.).child(Device::Mac.at(28., 32., 56.));
    let arrow = |path: &str| {
        canvas(
            Shape::new()
                .stroke_svg(path, 1.5, LineCap::Round, th.ink2)
                .stroke_svg(
                    "M12 12H16 M21 12H28 M33 12H36",
                    3.,
                    LineCap::Round,
                    brand::palette(th).chart_3,
                ),
        )
        .size(56., 54.)
    };
    if sync {
        for x in [56., 166.] {
            strip = strip.child(arrow("M0 12H52M47 7L52 12L47 17").absolute(x, 20.));
        }
        strip
            .child(Device::Server.at(138., 32., 56.))
            .child(Device::Studio.at(248., 32., 56.))
    } else {
        strip.child(arrow("M0 12H39A14 14 0 0 1 39 40H2M7 35L2 40L7 45").absolute(56., 4.))
    }
}

/// The two alternatives illustrate a decision from the morning brief. Neither is an action.
fn brief(th: &Theme) -> El {
    let question = "Should offline drafts sync when users reconnect?";
    let context = "Drafts now survive a restart, even without a connection.";
    let options = [
        (
            "Keep drafts on this device",
            "Drafts stay private on the device. Lose it and the drafts are gone.",
            draft_diagram(th, false),
        ),
        (
            "Sync across devices",
            "Users can switch devices, but the server gets a copy of every draft.",
            draft_diagram(th, true),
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
