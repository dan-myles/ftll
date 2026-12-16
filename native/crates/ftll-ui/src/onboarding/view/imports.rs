//! A scan only reads. The construct confirms the entire selection in one reply.
use super::*;
use ftll_protocol::setup::Scan;

fn title(th: &Theme, found: &Found) -> String {
    let (kind, item) = found.item.split_once(':').unwrap_or(("", &found.item));
    match kind {
        "rule" if item.ends_with("agents-md") => "AGENTS.md".into(),
        "rule" if item.ends_with("claude-md") => "CLAUDE.md".into(),
        "rule" => localized!(th, "{item} rules", "Reglas de {item}"),
        "agent" => localized!(th, "{item} agent", "Agente {item}"),
        "mcp" => localized!(th, "{item} server", "Servidor {item}"),
        "skill" => localized!(th, "{item} skill", "Habilidad {item}"),
        _ => found.item.clone(),
    }
}

fn notes(th: &Theme, scan: &Scan) -> impl Iterator<Item = El> {
    scan.notes
        .iter()
        .map(|n| text::para(th, n.clone(), text::UI).color(th.ink2))
}

fn copying(s: &State, th: &Theme, scan: &Scan) -> El {
    let ob = &s.onboarding;
    col()
        .key("found")
        .w_full()
        .gap(14.)
        .child(running_track(
            s,
            th,
            &localized!(
                th,
                "Copying {}",
                "Copiando {}",
                counted(th, ob.kept.len(), "item")
            ),
            ob.applying.since,
        ))
        .child(col().w_full().border_sides(glass::TOP, th.line).children(
            scan.found.iter().filter(|f| ob.kept.contains(&f.item)).map(|f| {
                agent::line(
                    th,
                    parts::Lamp::Signal,
                    &title(th, f),
                    &localized!(th, "Copying…", "Copiando…"),
                )
            }),
        ))
}

fn complete(s: &State, th: &Theme, imported: &ftll_protocol::setup::Imported) -> El {
    let mut rows = col().key("imported").w_full().border_sides(glass::TOP, th.line);
    for (kind, label) in [
        ("rule", localized!(th, "Project rules", "Reglas de proyecto")),
        ("mcp", th.tr("MCP servers").to_owned()),
        ("agent", th.tr("Agents").to_owned()),
        ("skill", th.tr("Skills").to_owned()),
    ] {
        let count = imported
            .items
            .iter()
            .filter(|i| i.split_once(':').is_some_and(|(k, _)| k == kind))
            .count();
        if count != 0 {
            rows = rows.child(agent::line(th, parts::Lamp::Live, &label, &count.to_string()));
        }
    }
    let mut details = vec![localized!(
        th,
        "Every machine gets the {} loadout.",
        "Todos los equipos reciben el perfil {}.",
        imported.loadout
    )];
    if imported.items.len() < s.onboarding.kept.len() {
        details.push(localized!(
            th,
            "Some selected items were no longer available. Scan again to check what changed.",
            "Algunos elementos ya no estaban disponibles. Vuelve a buscar para ver qué cambió."
        ));
    }
    if !imported.stored.is_empty() {
        details.push(localized!(
            th,
            "Your construct encrypted {}.",
            "Tu constructo cifró {}.",
            counted(th, imported.stored.len(), "secret")
        ));
    }
    if !imported.unset.is_empty() {
        details.push(localized!(
            th,
            "Set {} in Settings.",
            "Asigna un valor a {} en Ajustes.",
            imported.unset.join(", ")
        ));
    }
    rows.children(
        details
            .into_iter()
            .map(|t| text::para(th, t, text::UI).color(th.ink2).pt(10.)),
    )
}

pub(super) fn page(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let label = th.tr("Your setup");
    let heading = localized!(th, "Bring your tools along.", "Trae tus herramientas.");
    let lead = localized!(
        th,
        "Choose what to copy to your construct. Your originals stay on this Mac.",
        "Elige qué copiar a tu constructo. Los originales se quedan en este Mac."
    );
    let next = th.tr("Continue").to_owned();
    let Some(scan) = &ob.scan else {
        let content = if ob.scanning.busy() {
            running_track(
                s,
                th,
                th.tr("Reading Claude Code, OpenCode, Codex and Cursor"),
                ob.scanning.since,
            )
        } else {
            col()
        };
        return (
            label,
            heading,
            lead,
            content,
            Some((
                localized!(th, "Scan again", "Volver a buscar"),
                !ob.scanning.busy(),
            )),
        );
    };
    if scan.found.is_empty() {
        return (
            label,
            localized!(th, "Nothing to import.", "No hay nada que importar."),
            localized!(
                th,
                "No existing agent settings were found on this Mac.",
                "No se encontraron ajustes de agentes en este Mac."
            ),
            col()
                .w_full()
                .border_sides(glass::TOP, th.line)
                .child(agent::line(
                    th,
                    parts::Lamp::Live,
                    th.tr("This Mac"),
                    &localized!(th, "Scan complete", "Búsqueda completada"),
                ))
                .children(notes(th, scan)),
            Some((next, true)),
        );
    }
    if let Some(imported) = &ob.imported {
        return (
            label,
            localized!(th, "Your setup is ready.", "Tu configuración está lista."),
            localized!(
                th,
                "Review imported rules and tools in Settings at any time.",
                "Puedes revisar las reglas y herramientas importadas en Ajustes."
            ),
            complete(s, th, imported),
            Some((next, true)),
        );
    }
    if ob.applying.busy() {
        return (
            label,
            localized!(th, "Copying your setup…", "Copiando tu configuración…"),
            localized!(
                th,
                "FTLL is importing the items you selected.",
                "FTLL está importando los elementos que elegiste."
            ),
            copying(s, th, scan),
            Some((localized!(th, "Hide", "Ocultar"), true)),
        );
    }
    let primary = if ob.kept.is_empty() {
        next
    } else {
        localized!(th, "Import {}", "Importar {}", counted(th, ob.kept.len(), "item"))
    };
    (
        label,
        heading,
        lead,
        selection(s, th, scan),
        Some((primary, true)),
    )
}

pub(super) fn foot(s: &State, th: &Theme, label: String, enabled: bool) -> El {
    let ob = &s.onboarding;
    let row = row().key("onboarding-foot").center_y().gap(12.);
    if ob.applying.busy() {
        return row.child(hide_setup(th)).child(
            theme::button(th, "import-cancel", th.tr("Stop waiting"), Tone::Quiet)
                .on_press(State::cancel_import),
        );
    }
    if ob.installing.busy() {
        return row.child(hide_setup(th));
    }
    let row = row.child(action(th, label, enabled && !ob.running(), true));
    if ob.step == Step::Import && ob.scan.as_ref().is_some_and(|scan| scan.found.is_empty()) {
        row.child(
            theme::button(
                th,
                "import-again",
                &localized!(th, "Scan again", "Volver a buscar"),
                Tone::Quiet,
            )
            .on_press(State::scan_setups),
        )
    } else if ob.step == Step::Import && ob.imported.is_none() {
        row.child(
            theme::button(th, "onboarding-skip", th.tr("Skip"), Tone::Quiet).on_press(State::onboarding_skip),
        )
    } else {
        row.child(
            theme::button(th, "onboarding-back", th.tr("Back"), Tone::Quiet).on_press(State::onboarding_back),
        )
    }
}

/// One found item: kept or not, what it is, where from, and any secret it names.
fn found_row(s: &State, th: &Theme, found: &Found) -> El {
    let ob = &s.onboarding;
    let kept = ob.kept.contains(&found.item);
    let item = found.item.clone();
    let check = el()
        .size(16.0, 16.0)
        .radius(radius::CHIP)
        .center()
        .border(1.0, if kept { th.ink } else { th.line_strong })
        .fill(if kept { th.ink } else { rune::Color::TRANSPARENT })
        .motion(motion::HAND)
        .children(kept.then(|| motion::appear(parts::glyph(parts::Glyph::Check, th.base).key("tick"))));
    let secrets = (!found.secrets.is_empty()).then(|| {
        let names: Vec<&str> = found.secrets.iter().map(|x| x.name.as_str()).collect();
        let missing = found.secrets.iter().any(|x| !x.has_value);
        row().gap(space::X2).center_y().child(
            text::para(
                th,
                localized!(
                    th,
                    "Looks like a secret: {}. {}",
                    "Parece un secreto: {}. {}",
                    names.join(", "),
                    if missing {
                        th.tr("Some have no value here; set them later in Settings.")
                    } else {
                        th.tr("Stored encrypted on the construct, never shown.")
                    }
                ),
                text::UI,
            )
            .color(th.ink3)
            .grow(1.0)
            .shrink(),
        )
    });
    let label = title(th, found);
    let r = row()
        .key(format!("found-{}", found.item))
        .role("checkbox")
        .checked(kept)
        .label(format!("{} · {label}", found.source.name()))
        .focusable(true)
        .w_full()
        .py(space::X2 + 2.0)
        .px(space::X2)
        .gap(space::X3)
        .radius(radius::CONTROL)
        .child(el().pt(2.0).child(check))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .gap(space::X3)
                        .center_y()
                        .child(
                            text::para(th, label, brand::BODY)
                                .shrink()
                                .min_w(0.)
                                .color(th.ink),
                        )
                        .child(el().grow(1.0))
                        .child(
                            text::clipped(th, found.from.clone(), text::FIGURE)
                                .color(th.ink3)
                                .shrink(),
                        ),
                )
                .child(text::para(th, found.detail.clone(), text::UI).color(th.ink2))
                .children(secrets),
        );
    motion::hover(r.hit(), th.hover)
        .press_fill(th.select)
        .on_press(move |s: &mut State| s.toggle_kept(&item))
}

fn selection(s: &State, th: &Theme, scan: &Scan) -> El {
    let ob = &s.onboarding;
    let sources: Vec<&str> = {
        let mut seen = Vec::new();
        for f in &scan.found {
            if !seen.contains(&f.source.name()) {
                seen.push(f.source.name());
            }
        }
        seen
    };
    // Dogfood follow-ups (F3): all or none at once, and each tool's group on its own.
    let everything = {
        row()
            .key("found-all")
            .w_full()
            .px(space::X2)
            .gap(space::X2)
            .center_y()
            .child(motion::words(
                th,
                text::line(
                    th,
                    localized!(
                        th,
                        "{} of {} chosen",
                        "{} de {} seleccionados",
                        ob.kept.len(),
                        scan.found.len()
                    ),
                    text::UI,
                )
                .color(th.ink3)
                .key(format!("chosen-{}", ob.kept.len())),
            ))
            .child(el().grow(1.0))
            .child(
                theme::button(th, "found-select-all", th.tr("Select all"), Tone::Quiet)
                    .on_press(|s: &mut State| s.keep_all(true)),
            )
            .child(
                theme::button(th, "found-select-none", th.tr("Select none"), Tone::Quiet)
                    .on_press(|s: &mut State| s.keep_all(false)),
            )
    };
    // Keep the selection count and Import reachable even for a long scan.
    let mut list = col()
        .key("import-items")
        .w_full()
        .max_h(448.)
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .gap(space::X1);
    for source in &sources {
        let group: Vec<&Found> = scan.found.iter().filter(|f| f.source.name() == *source).collect();
        let kept = group.iter().filter(|f| ob.kept.contains(&f.item)).count();
        let toggle = {
            let (words, on) = if kept == group.len() {
                (th.tr("Select none"), false)
            } else {
                (th.tr("Select all"), true)
            };
            let name = source.to_string();
            theme::button(th, &format!("found-group-{}", slug(source)), words, Tone::Quiet)
                .label(localized!(th, "{words} from {source}", "{words} de {source}"))
                .on_press(move |s: &mut State| s.keep_group(&name, on))
        };
        list = list.child(
            row()
                .key(format!("source-{}", slug(source)))
                .px(space::X2)
                .pt(space::X3)
                .pb(space::X1)
                .gap(space::X2)
                .center_y()
                .child(text::line(th, *source, text::UI_STRONG).color(th.ink))
                .child(motion::words(
                    th,
                    text::line(
                        th,
                        localized!(th, "{kept} of {}", "{kept} de {}", group.len()),
                        text::FIGURE,
                    )
                    .key(format!("kept-{kept}"))
                    .color(th.ink3),
                ))
                .child(el().grow(1.0))
                .child(toggle),
        );
        for f in group {
            list = list.child(found_row(s, th, f));
        }
    }
    col()
        .key("found")
        .w_full()
        .gap(space::X1)
        .child(everything)
        .child(list)
        .children(notes(th, scan))
}

/// A tool's name as a key: "Claude Code" is `claude-code`.
fn slug(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}
