//! The language Steam says the game is in, as the player set it for this
//! game in their Steam library, which a game sold on Steam starts in
//! before the system's.
//!
//! Voxear does not ship Steamworks, which each developer has from Valve
//! under their own agreement. A game on Steam puts the SDK's redistributable library beside
//! its executable (`steam_api64.dll` on Windows, `libsteam_api.so` on
//! Linux, `libsteam_api.dylib` on macOS, from the SDK's
//! `redistributable_bin`), or names it with `VOXEAR_STEAMWORKS`. Voxear
//! starts Steam with it as the game starts (see `voxear_platform::steam`),
//! and with Steam running asks it the game's language. With no library, or
//! no Steam, there is none, and the system's language is used as before.

/// Steam's names for its languages, and their codes.
const LANGUAGES: [(&str, &str); 30] = [
    ("arabic", "ar"),
    ("bulgarian", "bg"),
    ("schinese", "zh-Hans"),
    ("tchinese", "zh-Hant"),
    ("czech", "cs"),
    ("danish", "da"),
    ("dutch", "nl"),
    ("english", "en"),
    ("finnish", "fi"),
    ("french", "fr"),
    ("german", "de"),
    ("greek", "el"),
    ("hungarian", "hu"),
    ("indonesian", "id"),
    ("italian", "it"),
    ("japanese", "ja"),
    ("koreana", "ko"),
    ("norwegian", "no"),
    ("polish", "pl"),
    ("portuguese", "pt"),
    ("brazilian", "pt-BR"),
    ("romanian", "ro"),
    ("russian", "ru"),
    ("spanish", "es"),
    ("latam", "es-419"),
    ("swedish", "sv"),
    ("thai", "th"),
    ("turkish", "tr"),
    ("ukrainian", "uk"),
    ("vietnamese", "vi"),
];

/// The game's language as Steam has it, by its code; none without the
/// developer's Steamworks library or without Steam running.
pub fn steam_language() -> Option<String> {
    code_of(&voxear_platform::steam::get()?.game_language()?)
}

/// A language's code by Steam's name for it.
fn code_of(steam: &str) -> Option<String> {
    LANGUAGES.iter().find(|(name, _)| *name == steam.trim()).map(|(_, code)| code.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steams_names_for_languages_are_read_as_codes() {
        assert_eq!(code_of("schinese").as_deref(), Some("zh-Hans"));
        assert_eq!(code_of("brazilian").as_deref(), Some("pt-BR"));
        assert_eq!(code_of("koreana").as_deref(), Some("ko"));
        assert_eq!(code_of("klingon"), None);
    }
}
