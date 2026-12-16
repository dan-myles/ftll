//! Add a GitHub repository, then choose where its first thread works.
use super::*;

pub(super) fn page(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let repo = localized!(th, "GitHub repository", "Repositorio de GitHub");
    if !ob.another_repo
        && let Some(p) = super::super::chosen_project(s)
    {
        let worktree = matches!(
            s.new_thread_workspace(&p.id),
            ftll_protocol::WorkspaceChoice::NewWorktree { .. }
        );
        let lead = if worktree {
            localized!(
                th,
                "Each new thread gets its own worktree. Choose “In the checkout” to work directly in the repository instead.",
                "Cada hilo nuevo tiene su propio árbol de trabajo. Elige «En la copia de trabajo» para trabajar directamente en el repositorio."
            )
        } else {
            th.tr("Threads work in the checkout itself, on whatever is checked out.")
                .to_owned()
        };
        let short = p.repo.as_ref().map_or(p.name.as_str(), |key| key.short());
        let summary = col()
            .key("project-facts")
            .w_full()
            .gap(18.)
            .child(
                col()
                    .w_full()
                    .gap(6.)
                    .py(14.)
                    .border_sides([1., 0., 1., 0.], th.line)
                    .child(text::line(th, repo, brand::geist(13., 400., 18.)).color(th.ink2))
                    .child(text::para(th, short, brand::CODE).color(th.ink)),
            )
            .child(
                col()
                    .gap(9.)
                    .child(text::line(th, th.tr("New threads"), brand::geist(13., 400., 18.)).color(th.ink2))
                    .child(row().child(parts::segmented_on(
                        th,
                        "project-workspace",
                        &[th.tr("In a worktree"), th.tr("In the checkout")],
                        if worktree { 0 } else { 1 },
                        pick_workspace,
                    ))),
            );
        return (
            th.tr("First project"),
            localized!(th, "Set up {}.", "Configura {}.", p.name),
            lead,
            summary,
            Some((localized!(th, "Use {}", "Usar {}", p.name), true)),
        );
    }
    let field = crate::scripts::view::repo_field(th, &ob.repo)
        .key("project-repo")
        .label(repo.clone())
        .placeholder(
            localized!(
                th,
                "owner/name or https://github.com/owner/name",
                "usuario/nombre o https://github.com/usuario/nombre"
            ),
            th.ink3,
        )
        .on_edit(|s: &mut State| &mut s.onboarding.repo)
        .on_submit(|s: &mut State, _| s.onboarding_repo())
        .on_escape(|s: &mut State, _| s.onboarding_back());
    (
        th.tr("First project"),
        localized!(th, "Choose a project.", "Elige un proyecto."),
        localized!(
            th,
            "Add a GitHub repository to open your first thread when setup finishes. You can also add one later.",
            "Añade un repositorio de GitHub para abrir tu primer hilo al terminar la configuración. También puedes añadirlo más tarde."
        ),
        col()
            .w_full()
            .gap(8.)
            .child(text::line(th, repo, brand::geist(13., 400., 18.)).color(th.ink2))
            .child(field),
        Some((th.tr("Add repo").to_owned(), !ob.repo.text.trim().is_empty())),
    )
}

pub(super) fn foot(s: &State, th: &Theme, title: String, enabled: bool) -> El {
    let ob = &s.onboarding;
    let buttons = row().key("onboarding-foot").w_full().gap(12.).center_y();
    if !ob.another_repo && super::super::chosen_project(s).is_some() {
        return buttons.child(action(th, title, true, true)).child(
            theme::button(th, "project-another", th.tr("Add another"), Tone::Quiet).on_press_tx(
                |s: &mut State, tx: &mut Tx| {
                    s.onboarding.another_repo = true;
                    tx.focus("project-repo", false);
                },
            ),
        );
    }
    let primary = Button::new(title)
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if ob.adding.busy() {
            Look::Busy
        } else if enabled {
            Look::Rest
        } else {
            Look::Disabled
        })
        .build(th)
        .key("project-choose")
        .on_press(State::onboarding_repo);
    let other = if ob.another_repo {
        theme::button(th, "onboarding-back", th.tr("Back"), Tone::Quiet).on_press(State::onboarding_back)
    } else {
        theme::button(
            th,
            "onboarding-skip",
            &localized!(th, "Later", "Más tarde"),
            Tone::Quiet,
        )
        .on_press(State::onboarding_skip)
    };
    buttons.child(primary).child(other)
}
