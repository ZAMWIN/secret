//! Small local emoji catalogue for the composer picker.
//!
//! No third-party emoji data or remote font download is used. The Iced shell
//! relies on Windows system font fallback for colour glyphs; this module only
//! supplies searchable code points (see `DECISIONS.md`).

/// One category of the picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Smileys,
    Gestures,
    Hearts,
    Objects,
}

impl Category {
    /// English label shown as a section header.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Smileys => "Smileys",
            Self::Gestures => "Gestures",
            Self::Hearts => "Hearts",
            Self::Objects => "Objects",
        }
    }
}

/// Emoji with a short searchable name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Emoji {
    pub glyph: &'static str,
    pub name: &'static str,
    pub category: Category,
}

/// The bundled palette (24 entries across four categories).
pub const EMOJIS: [Emoji; 24] = [
    Emoji {
        glyph: "😀",
        name: "grin",
        category: Category::Smileys,
    },
    Emoji {
        glyph: "😂",
        name: "joy",
        category: Category::Smileys,
    },
    Emoji {
        glyph: "🙂",
        name: "smile",
        category: Category::Smileys,
    },
    Emoji {
        glyph: "😍",
        name: "heart eyes",
        category: Category::Smileys,
    },
    Emoji {
        glyph: "😎",
        name: "cool",
        category: Category::Smileys,
    },
    Emoji {
        glyph: "🤔",
        name: "thinking",
        category: Category::Smileys,
    },
    Emoji {
        glyph: "👍",
        name: "thumbs up",
        category: Category::Gestures,
    },
    Emoji {
        glyph: "👎",
        name: "thumbs down",
        category: Category::Gestures,
    },
    Emoji {
        glyph: "👏",
        name: "clap",
        category: Category::Gestures,
    },
    Emoji {
        glyph: "🙏",
        name: "thanks",
        category: Category::Gestures,
    },
    Emoji {
        glyph: "🤝",
        name: "handshake",
        category: Category::Gestures,
    },
    Emoji {
        glyph: "✌️",
        name: "victory",
        category: Category::Gestures,
    },
    Emoji {
        glyph: "❤️",
        name: "heart",
        category: Category::Hearts,
    },
    Emoji {
        glyph: "💙",
        name: "blue heart",
        category: Category::Hearts,
    },
    Emoji {
        glyph: "💚",
        name: "green heart",
        category: Category::Hearts,
    },
    Emoji {
        glyph: "💜",
        name: "purple heart",
        category: Category::Hearts,
    },
    Emoji {
        glyph: "🔥",
        name: "fire",
        category: Category::Hearts,
    },
    Emoji {
        glyph: "✨",
        name: "sparkles",
        category: Category::Hearts,
    },
    Emoji {
        glyph: "📎",
        name: "paperclip",
        category: Category::Objects,
    },
    Emoji {
        glyph: "📷",
        name: "camera",
        category: Category::Objects,
    },
    Emoji {
        glyph: "🎨",
        name: "art",
        category: Category::Objects,
    },
    Emoji {
        glyph: "🚀",
        name: "rocket",
        category: Category::Objects,
    },
    Emoji {
        glyph: "✅",
        name: "check",
        category: Category::Objects,
    },
    Emoji {
        glyph: "🎉",
        name: "party",
        category: Category::Objects,
    },
];

/// Filter by a case-insensitive name fragment.
#[must_use]
pub fn search(query: &str) -> Vec<Emoji> {
    let needle = query.trim().to_lowercase();
    EMOJIS
        .iter()
        .copied()
        .filter(|emoji| needle.is_empty() || emoji.name.contains(&needle))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_and_search() {
        assert_eq!(EMOJIS.len(), 24);
        assert_eq!(search("heart").len(), 5);
        assert_eq!(search("").len(), 24);
    }
}
