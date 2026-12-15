//! Rune supplies these captions, context menus and assistive labels. Keep the
//! menu identities in English so Rune can insert its standard commands.
use super::Language;
use rune::Label;

pub(crate) fn install(language: Language) {
    match language {
        Language::English => {
            rune::labels::set_locale("en");
            rune::set_labels(|_| None);
        }
        Language::Spanish => {
            rune::labels::set_locale("es");
            rune::set_labels(spanish);
        }
    }
}

fn spanish(label: Label<'_>) -> Option<String> {
    Some(
        match label {
            Label::Cut => "Cortar",
            Label::Copy => "Copiar",
            Label::Paste => "Pegar",
            Label::SelectAll => "Seleccionar todo",
            Label::Undo => "Deshacer",
            Label::Redo => "Rehacer",
            Label::LearnSpelling => "Aprender palabra",
            Label::NoGuesses => "Sin sugerencias",
            Label::Spellcheck => "Revisar ortografía",
            Label::SpellcheckLanguages => "Idiomas de corrección",
            Label::Menu("File") => "Archivo",
            Label::Menu("Edit") => "Edición",
            Label::Menu("View") => "Visualización",
            Label::Menu("Window") => "Ventana",
            Label::Menu("Help") => "Ayuda",
            Label::Minimize => "Minimizar",
            Label::Maximize => "Maximizar",
            Label::Restore => "Restaurar",
            Label::Zoom => "Zoom",
            Label::Close => "Cerrar",
            Label::BringAllToFront => "Traer todo al frente",
            Label::StartDictation => "Iniciar dictado",
            Label::EmojiAndSymbols => "Emojis y símbolos",
            Label::About(name) => return Some(format!("Acerca de {name}")),
            Label::Services => "Servicios",
            Label::Hide(name) => return Some(format!("Ocultar {name}")),
            Label::HideOthers => "Ocultar las demás",
            Label::ShowAll => "Mostrar todo",
            Label::Quit(name) => return Some(format!("Salir de {name}")),
            Label::MoreNestedLines(1) => "1 línea anidada más",
            Label::MoreNestedLines(n) => return Some(format!("{n} líneas anidadas más")),
            Label::OpenLink => "Abrir enlace",
            Label::CopyLink => "Copiar enlace",
            Label::SaveImageAs => "Guardar imagen como…",
            Label::CopyImage => "Copiar imagen",
            Label::CopyImageAddress => "Copiar dirección de la imagen",
            Label::Key("Shift") => "Mayús",
            Label::Key("Page Up") => "Re Pág",
            Label::Key("Page Down") => "Av Pág",
            Label::Key("Home") => "Inicio",
            Label::Key("End") => "Fin",
            Label::Key("Space") => "Espacio",
            Label::Key("Delete") => "Supr",
            Label::Key("Backspace") => "Retroceso",
            Label::Key("Return" | "Enter") => "Intro",
            Label::Clear => "Borrar",
            Label::CloseTab => "Cerrar pestaña",
            Label::Working => "En curso",
            Label::NeedsAttention => "Requiere atención",
            Label::Unread => "Sin leer",
            Label::Failed => "Error",
            Label::Loading => "Cargando",
            Label::Search(None) => "Buscar",
            Label::Search(Some(name)) => return Some(format!("Buscar {name}")),
            Label::ZoomIn => "Ampliar",
            Label::ZoomOut => "Reducir",
            Label::ZoomToFit => "Ajustar al tamaño",
            Label::ContextMenu => "Menú contextual",
            Label::MoveUp => "Subir",
            Label::MoveDown => "Bajar",
            Label::PreviousMatch => "Coincidencia anterior",
            Label::NextMatch => "Coincidencia siguiente",
            Label::NoMatches => "Sin coincidencias",
            Label::MatchCount(current, total) => return Some(format!("{current} de {total}")),
            _ => return None,
        }
        .to_owned(),
    )
}
