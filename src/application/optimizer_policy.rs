//! Game metadata can inform the explanation, never authorize a file mutation.

use crate::domain::game::Game;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualOnly {
    ProtectedOrCompetitive,
    CompatibilityUnverified,
}

impl ManualOnly {
    pub fn for_game(game: &Game) -> Self {
        // No release-approved game/optimizer combinations currently exist.
        // These labels are explanatory only; no engine or anti-cheat scan.
        let fields = [
            game.name.as_str(),
            game.executable.to_str().unwrap_or_default(),
            game.install_dir.to_str().unwrap_or_default(),
            game.notes.as_str(),
        ];
        let protected = fields.iter().any(|field| {
            let field = field.to_ascii_lowercase();
            [
                "fortnite",
                "valorant",
                "counter-strike",
                "cs2.exe",
                "warzone",
                "apex legends",
                "anti-cheat",
                "anticheat",
                "battleye",
                "game pass",
                "xboxgames",
                "windowsapps",
            ]
            .iter()
            .any(|marker| field.contains(marker))
        });
        if protected {
            Self::ProtectedOrCompetitive
        } else {
            Self::CompatibilityUnverified
        }
    }

    pub const fn reason(self) -> &'static str {
        match self {
            Self::ProtectedOrCompetitive => {
                "Juego protegido o competitivo: Cervus no modifica sus archivos."
            }
            Self::CompatibilityUnverified => {
                "Compatibilidad no verificada: Cervus no modifica archivos del juego."
            }
        }
    }
}
