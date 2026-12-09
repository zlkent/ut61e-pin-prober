use serde::{Deserialize, Serialize};

/// Supported UI / CLI / export languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "zh-CN", alias = "zh", alias = "zh_CN")]
    ZhCn,
    #[serde(rename = "en-US", alias = "en", alias = "en_US")]
    EnUs,
}

impl Language {
    pub const ALL: &'static [Language] = &[Language::ZhCn, Language::EnUs];

    pub fn from_code(s: &str) -> Option<Self> {
        let norm = s.trim().to_ascii_lowercase();
        match norm.as_str() {
            "zh" | "zh-cn" | "zh_cn" | "cn" => Some(Language::ZhCn),
            "en" | "en-us" | "en_us" => Some(Language::EnUs),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Language::ZhCn => "zh-CN",
            Language::EnUs => "en-US",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Language::ZhCn => "中文",
            Language::EnUs => "EN",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Language::ZhCn => "简体中文",
            Language::EnUs => "English",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Language::ZhCn => Language::EnUs,
            Language::EnUs => Language::ZhCn,
        }
    }
}

#[inline]
pub fn tr<'a>(lang: Language, zh: &'a str, en: &'a str) -> &'a str {
    match lang {
        Language::ZhCn => zh,
        Language::EnUs => en,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_parsing_toggle_and_serde() {
        assert_eq!(Language::default(), Language::ZhCn);
        assert_eq!(Language::from_code("zh"), Some(Language::ZhCn));
        assert_eq!(Language::from_code("zh-CN"), Some(Language::ZhCn));
        assert_eq!(Language::from_code("EN"), Some(Language::EnUs));
        assert_eq!(Language::from_code("en_US"), Some(Language::EnUs));
        assert_eq!(Language::from_code("fr"), None);

        assert_eq!(Language::ZhCn.toggle(), Language::EnUs);
        assert_eq!(Language::EnUs.toggle(), Language::ZhCn);

        assert_eq!(tr(Language::ZhCn, "中", "En"), "中");
        assert_eq!(tr(Language::EnUs, "中", "En"), "En");

        let s_en = serde_json::to_string(&Language::EnUs).unwrap();
        assert_eq!(s_en, "\"en-US\"");
        let parsed: Language = serde_json::from_str("\"en\"").unwrap();
        assert_eq!(parsed, Language::EnUs);
        let parsed_zh: Language = serde_json::from_str("\"zh\"").unwrap();
        assert_eq!(parsed_zh, Language::ZhCn);
    }
}
