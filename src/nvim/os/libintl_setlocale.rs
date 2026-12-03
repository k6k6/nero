// Adapted from GNU gettext 0.20.1 `setlocale.c`.
// Copyright (C) 2009, 2011, 2013, 2018 Free Software Foundation, Inc.
// Licensed under LGPL-2.1-or-later; see src/xdiff/COPYING.
#![forbid(unsafe_code)]

mod langid;
mod tables;

use std::ffi::CStr;
use std::ops::Range;

use langid::LANGID_TABLE;
use tables::{COUNTRY_TABLE, LANGUAGE_TABLE, Table};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum CrtCategory {
    All,
    Collate,
    Ctype,
    Monetary,
    Numeric,
    Time,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Category {
    Crt(CrtCategory),
    Messages,
}

impl Category {
    pub(crate) fn env_name(self) -> &'static CStr {
        match self {
            Self::Crt(CrtCategory::All) => c"LC_ALL",
            Self::Crt(CrtCategory::Collate) => c"LC_COLLATE",
            Self::Crt(CrtCategory::Ctype) => c"LC_CTYPE",
            Self::Crt(CrtCategory::Monetary) => c"LC_MONETARY",
            Self::Crt(CrtCategory::Numeric) => c"LC_NUMERIC",
            Self::Crt(CrtCategory::Time) => c"LC_TIME",
            Self::Messages => c"LC_MESSAGES",
        }
    }
}

const ENVIRONMENT_ORDER: [Category; 6] = [
    Category::Crt(CrtCategory::Ctype),
    Category::Crt(CrtCategory::Numeric),
    Category::Crt(CrtCategory::Time),
    Category::Crt(CrtCategory::Collate),
    Category::Crt(CrtCategory::Monetary),
    Category::Messages,
];

pub(crate) trait Host {
    fn setlocale(&mut self, category: CrtCategory, locale: Option<&[u8]>) -> Option<Vec<u8>>;
    fn getenv(&self, name: &CStr) -> Option<Vec<u8>>;
    fn default_locale_name(&self) -> Vec<u8>;
    /// Reports whether the C runtime supports `locale`, without setting it.
    fn locale_exists(&self, locale: &[u8]) -> bool;
}

const MESSAGES_LOCALE_CAPACITY: usize = 64;

pub(crate) struct Libintl<H> {
    host: H,
    messages: Option<Vec<u8>>,
}

impl<H: Host> Libintl<H> {
    pub(crate) const fn new(host: H) -> Self {
        Self {
            host,
            messages: None,
        }
    }

    pub(crate) fn setlocale(
        &mut self,
        category: Category,
        locale: Option<&[u8]>,
    ) -> Option<Vec<u8>> {
        match locale {
            None => self.query(category),
            Some([]) if category == Category::Crt(CrtCategory::All) => {
                self.set_all_from_environment()
            }
            Some([]) => {
                let locale = self.locale_from_environment(category);
                self.setlocale_single(category, &locale)
            }
            Some(locale) if category == Category::Crt(CrtCategory::All) => {
                let original = self.host.setlocale(CrtCategory::All, None)?;
                self.setlocale_unixlike(CrtCategory::All, locale)?;
                if locale.contains(&b'.')
                    && self.host.setlocale(CrtCategory::Ctype, None).as_deref() == Some(b"C")
                {
                    self.restore_all(Some(original.as_slice()));
                    None
                } else {
                    self.query(Category::Crt(CrtCategory::All))
                }
            }
            Some(locale) => self.setlocale_single(category, locale),
        }
    }

    fn query(&mut self, category: Category) -> Option<Vec<u8>> {
        match category {
            Category::Crt(category) => self.host.setlocale(category, None),
            Category::Messages => Some(self.messages.clone().unwrap_or_else(|| b"C".to_vec())),
        }
    }

    fn setlocale_single(&mut self, category: Category, locale: &[u8]) -> Option<Vec<u8>> {
        match category {
            Category::Crt(category) => self.setlocale_unixlike(category, locale),
            Category::Messages => {
                let locale = &locale[..locale.len().min(MESSAGES_LOCALE_CAPACITY - 1)];
                self.messages = Some(locale.to_vec());
                Some(locale.to_vec())
            }
        }
    }

    fn locale_from_environment(&self, category: Category) -> Vec<u8> {
        [c"LC_ALL", category.env_name(), c"LANG"]
            .into_iter()
            .find_map(|name| self.host.getenv(name).filter(|locale| !locale.is_empty()))
            .unwrap_or_else(|| self.host.default_locale_name())
    }

    fn set_all_from_environment(&mut self) -> Option<Vec<u8>> {
        let original = self.host.setlocale(CrtCategory::All, None)?;
        let mut base = self.locale_from_environment(Category::Crt(CrtCategory::Ctype));
        let first_category = if self.setlocale_unixlike(CrtCategory::All, &base).is_some() {
            1
        } else {
            base = b"C".to_vec();
            if self.setlocale_unixlike(CrtCategory::All, &base).is_none() {
                self.restore_all(Some(original.as_slice()));
                return None;
            }
            0
        };

        if base.contains(&b'.')
            && self.host.setlocale(CrtCategory::Ctype, None).as_deref() == Some(b"C")
        {
            self.restore_all(Some(original.as_slice()));
            return None;
        }

        for category in ENVIRONMENT_ORDER.into_iter().skip(first_category) {
            let locale = self.locale_from_environment(category);
            if (locale != base || category == Category::Messages)
                && self.setlocale_single(category, &locale).is_none()
            {
                self.restore_all(Some(original.as_slice()));
                return None;
            }
        }

        self.query(Category::Crt(CrtCategory::All))
    }

    fn restore_all(&mut self, original: Option<&[u8]>) {
        if let Some(locale) = original.filter(|locale| !locale.is_empty()) {
            let _ = self.host.setlocale(CrtCategory::All, Some(locale));
        }
    }

    fn setlocale_unixlike(&mut self, category: CrtCategory, locale: &[u8]) -> Option<Vec<u8>> {
        find_locale(locale, |name| self.host.setlocale(category, Some(name)))
    }

    /// Reports whether [`Self::setlocale`] would accept `locale` for a C runtime category,
    /// without setting it.
    pub(crate) fn locale_exists(&self, locale: &[u8]) -> bool {
        find_locale(locale, |name| self.host.locale_exists(name).then_some(())).is_some()
    }
}

/// Returns the first result of `try_name` for `locale` and the C runtime names that gettext's
/// `setlocale_unixlike()` derives from it, tried in its order.
fn find_locale<T>(locale: &[u8], mut try_name: impl FnMut(&[u8]) -> Option<T>) -> Option<T> {
    let locale = if locale == b"POSIX" {
        &b"C"[..]
    } else {
        locale
    };
    if let Some(result) = try_name(locale) {
        return Some(result);
    }
    if locale.len() >= 64 {
        return None;
    }

    let without_codeset = remove_codeset(locale);
    if without_codeset != locale
        && let Some(result) = try_name(&without_codeset)
    {
        return Some(result);
    }

    let language_range = table_range(LANGUAGE_TABLE, &without_codeset);
    for (_, name) in &LANGUAGE_TABLE[language_range.clone()] {
        if let Some(result) = try_name(name.as_bytes()) {
            return Some(result);
        }
    }

    let underscore = without_codeset.iter().position(|&byte| byte == b'_')?;
    let territory_start = underscore + 1;
    let territory_end = without_codeset[territory_start..]
        .iter()
        .position(|&byte| byte == b'@')
        .map_or(without_codeset.len(), |offset| territory_start + offset);
    let mut language = without_codeset[..underscore].to_vec();
    language.extend_from_slice(&without_codeset[territory_end..]);
    let country = &without_codeset[territory_start..territory_end];

    let language_range = table_range(LANGUAGE_TABLE, &language);
    if language_range.is_empty() {
        return None;
    }

    let country_range = table_range(COUNTRY_TABLE, country);
    for (_, language_name) in &LANGUAGE_TABLE[language_range.clone()] {
        for (_, country_name) in &COUNTRY_TABLE[country_range.clone()] {
            let candidate = format!("{language_name}_{country_name}");
            if let Some(result) = try_name(candidate.as_bytes()) {
                return Some(result);
            }
        }
    }

    LANGUAGE_TABLE[language_range]
        .iter()
        .find_map(|(_, language_name)| try_name(language_name.as_bytes()))
}

fn remove_codeset(locale: &[u8]) -> Vec<u8> {
    let Some(dot) = locale.iter().position(|&byte| byte == b'.') else {
        return locale.to_vec();
    };
    let modifier = locale[dot..]
        .iter()
        .position(|&byte| byte == b'@')
        .map(|offset| dot + offset);
    let mut result = locale[..dot].to_vec();
    if let Some(modifier) = modifier {
        result.extend_from_slice(&locale[modifier..]);
    }
    result
}

fn table_range(table: &Table, key: &[u8]) -> Range<usize> {
    let start = table.partition_point(|(code, _)| code.as_bytes() < key);
    let end = table.partition_point(|(code, _)| code.as_bytes() <= key);
    start..end
}

/// Names a Windows language ID as gettext 0.20.1's
/// `gl_locale_name_from_win32_LANGID()` does, or returns `None` where it
/// returns "C".
pub(crate) fn locale_name_from_langid(langid: u16) -> Option<&'static str> {
    let primary = langid & 0x3ff;
    let sublanguage = langid >> 10;
    let index = LANGID_TABLE
        .binary_search_by_key(&primary, |&(id, _, _)| id)
        .ok()?;
    let (_, language, sublanguages) = LANGID_TABLE[index];
    Some(
        sublanguages
            .binary_search_by_key(&sublanguage, |&(id, _)| id)
            .map_or(language, |index| sublanguages[index].1),
    )
}

/// Names the display languages `langids`, most preferred first, as a `$LANGUAGE` value. Skips
/// those [`locale_name_from_langid()`] cannot name and ends at the first English one, since
/// messages are written in English.
pub(crate) fn display_language_list(langids: impl IntoIterator<Item = u16>) -> Option<String> {
    let mut names = Vec::new();
    for name in langids.into_iter().filter_map(locale_name_from_langid) {
        names.push(name);
        if name == "en" || name.starts_with("en_") {
            break;
        }
    }
    (!names.is_empty()).then(|| names.join(":"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    struct FakeHost {
        environment: HashMap<Vec<u8>, Vec<u8>>,
        locales: HashMap<CrtCategory, Vec<u8>>,
        default: Vec<u8>,
        rejected: HashSet<(CrtCategory, Vec<u8>)>,
        accepted: Option<HashSet<Vec<u8>>>,
        attempts: Vec<(CrtCategory, Vec<u8>)>,
    }

    impl FakeHost {
        fn new() -> Self {
            Self {
                environment: HashMap::new(),
                locales: [
                    CrtCategory::All,
                    CrtCategory::Collate,
                    CrtCategory::Ctype,
                    CrtCategory::Monetary,
                    CrtCategory::Numeric,
                    CrtCategory::Time,
                ]
                .into_iter()
                .map(|category| (category, b"C".to_vec()))
                .collect(),
                default: b"en_US".to_vec(),
                rejected: HashSet::new(),
                accepted: None,
                attempts: Vec::new(),
            }
        }

        fn env(&mut self, name: &CStr, value: &[u8]) {
            self.environment
                .insert(name.to_bytes().to_vec(), value.to_vec());
        }
    }

    impl Host for FakeHost {
        fn setlocale(&mut self, category: CrtCategory, locale: Option<&[u8]>) -> Option<Vec<u8>> {
            let Some(locale) = locale else {
                return self.locales.get(&category).cloned();
            };
            self.attempts.push((category, locale.to_vec()));
            if self.rejected.contains(&(category, locale.to_vec()))
                || self
                    .accepted
                    .as_ref()
                    .is_some_and(|accepted| !accepted.contains(locale))
            {
                return None;
            }

            if category == CrtCategory::All {
                self.locales.insert(CrtCategory::All, locale.to_vec());
                for category in [
                    CrtCategory::Collate,
                    CrtCategory::Ctype,
                    CrtCategory::Monetary,
                    CrtCategory::Numeric,
                    CrtCategory::Time,
                ] {
                    if !(locale == b"xx.UTF-8" && category == CrtCategory::Ctype) {
                        self.locales.insert(category, locale.to_vec());
                    }
                }
            } else {
                self.locales.insert(category, locale.to_vec());
            }
            Some(locale.to_vec())
        }

        fn getenv(&self, name: &CStr) -> Option<Vec<u8>> {
            self.environment.get(name.to_bytes()).cloned()
        }

        fn default_locale_name(&self) -> Vec<u8> {
            self.default.clone()
        }

        fn locale_exists(&self, locale: &[u8]) -> bool {
            self.accepted
                .as_ref()
                .is_none_or(|accepted| accepted.contains(locale))
        }
    }

    #[test]
    fn locale_environment_uses_nonempty_precedence() {
        let mut host = FakeHost::new();
        host.env(c"LC_ALL", b"");
        host.env(c"LC_CTYPE", b"de_DE");
        host.env(c"LANG", b"fr_FR");
        let locale = Libintl::new(host);

        assert_eq!(
            locale.locale_from_environment(Category::Crt(CrtCategory::Ctype)),
            b"de_DE"
        );
        assert_eq!(locale.locale_from_environment(Category::Messages), b"fr_FR");

        let mut host = locale.host;
        host.env(c"LC_ALL", b"it_IT");
        let locale = Libintl::new(host);
        assert_eq!(
            locale.locale_from_environment(Category::Crt(CrtCategory::Ctype)),
            b"it_IT"
        );
    }

    #[test]
    fn empty_all_locale_applies_category_environment_overrides() {
        let mut host = FakeHost::new();
        host.env(c"LC_CTYPE", b"de_DE");
        host.env(c"LC_TIME", b"fr_FR");
        host.env(c"LANG", b"es_ES");
        let mut locale = Libintl::new(host);

        assert!(
            locale
                .setlocale(Category::Crt(CrtCategory::All), Some(b""))
                .is_some()
        );
        assert_eq!(
            locale
                .host
                .locales
                .get(&CrtCategory::Ctype)
                .map(Vec::as_slice),
            Some(b"de_DE".as_slice())
        );
        assert_eq!(
            locale
                .host
                .locales
                .get(&CrtCategory::Time)
                .map(Vec::as_slice),
            Some(b"fr_FR".as_slice())
        );
        assert_eq!(locale.messages.as_deref(), Some(b"es_ES".as_slice()));
    }

    #[test]
    fn rejected_category_restores_the_original_all_locale() {
        let mut host = FakeHost::new();
        host.env(c"LC_CTYPE", b"invalid");
        host.rejected
            .insert((CrtCategory::All, b"invalid".to_vec()));
        host.rejected
            .insert((CrtCategory::Ctype, b"invalid".to_vec()));
        let mut locale = Libintl::new(host);

        assert_eq!(
            locale.setlocale(Category::Crt(CrtCategory::All), Some(b"")),
            None
        );
        assert_eq!(
            locale
                .host
                .locales
                .get(&CrtCategory::All)
                .map(Vec::as_slice),
            Some(b"C".as_slice())
        );
    }

    #[test]
    fn codeset_that_leaves_ctype_at_c_is_rejected_and_rolled_back() {
        let mut host = FakeHost::new();
        host.accepted = Some([b"C".to_vec(), b"xx.UTF-8".to_vec()].into_iter().collect());
        host.locales.insert(CrtCategory::Ctype, b"C".to_vec());
        let mut locale = Libintl::new(host);

        assert_eq!(
            locale.setlocale(Category::Crt(CrtCategory::All), Some(b"xx.UTF-8")),
            None
        );
        assert_eq!(
            locale
                .host
                .locales
                .get(&CrtCategory::All)
                .map(Vec::as_slice),
            Some(b"C".as_slice())
        );
    }

    #[test]
    fn failed_all_locale_does_not_attempt_codeset_rollback() {
        let mut host = FakeHost::new();
        host.rejected
            .insert((CrtCategory::All, b"xx.UTF-8".to_vec()));
        host.rejected.insert((CrtCategory::All, b"xx".to_vec()));
        let mut locale = Libintl::new(host);

        assert_eq!(
            locale.setlocale(Category::Crt(CrtCategory::All), Some(b"xx.UTF-8")),
            None
        );
        assert_eq!(
            locale.host.attempts,
            [
                (CrtCategory::All, b"xx.UTF-8".to_vec()),
                (CrtCategory::All, b"xx".to_vec()),
            ]
        );
    }

    #[test]
    fn maps_posix_codesets_and_language_country_names() {
        let mut host = FakeHost::new();
        host.accepted = Some(
            [b"C".to_vec(), b"German_Germany".to_vec(), b"SRB".to_vec()]
                .into_iter()
                .collect(),
        );
        let mut locale = Libintl::new(host);

        assert_eq!(
            locale.setlocale_unixlike(CrtCategory::Ctype, b"POSIX"),
            Some(b"C".to_vec())
        );
        assert_eq!(
            locale.setlocale_unixlike(CrtCategory::Ctype, b"de_DE.UTF-8"),
            Some(b"German_Germany".to_vec())
        );
        assert_eq!(
            locale.setlocale_unixlike(CrtCategory::Ctype, b"sr@cyrillic"),
            Some(b"SRB".to_vec())
        );
    }

    #[test]
    fn locale_exists_tries_gettext_names_without_setting_the_locale() {
        let mut host = FakeHost::new();
        host.accepted = Some([b"German_Germany".to_vec()].into_iter().collect());
        let locale = Libintl::new(host);

        assert!(locale.locale_exists(b"de_DE.UTF-8"));
        assert!(!locale.locale_exists(b"xx_YY"));
        assert!(locale.host.attempts.is_empty());
        assert_eq!(
            locale
                .host
                .locales
                .get(&CrtCategory::All)
                .map(Vec::as_slice),
            Some(b"C".as_slice())
        );
    }

    #[test]
    fn tries_duplicate_language_names_and_country_fallback_in_order() {
        let mut host = FakeHost::new();
        host.accepted = Some(HashSet::new());
        let mut locale = Libintl::new(host);

        assert_eq!(
            locale.setlocale_unixlike(CrtCategory::Ctype, b"gd_GB"),
            None
        );
        assert_eq!(locale.host.attempts.len(), 5);
        assert_eq!(
            locale.host.attempts[1..3]
                .iter()
                .map(|(_, locale)| locale.as_slice())
                .collect::<Vec<_>>(),
            [
                b"Gaelic (Scotland)_United Kingdom".as_slice(),
                b"Scottish Gaelic_United Kingdom".as_slice(),
            ]
        );

        locale.host.attempts.clear();
        assert_eq!(
            locale.setlocale_unixlike(CrtCategory::Ctype, b"uz_UZ"),
            None
        );
        assert_eq!(locale.host.attempts.len(), 3);
    }

    #[test]
    fn long_names_are_not_rewritten() {
        let mut host = FakeHost::new();
        host.accepted = Some(HashSet::new());
        let mut locale = Libintl::new(host);

        assert_eq!(
            locale.setlocale_unixlike(CrtCategory::Ctype, &[b'x'; 64]),
            None
        );
        assert_eq!(locale.host.attempts.len(), 1);
    }

    #[test]
    fn messages_locale_is_unvalidated_and_does_not_call_the_crt() {
        let mut locale = Libintl::new(FakeHost::new());

        assert_eq!(
            locale.setlocale(Category::Messages, Some(b"bogus_XX")),
            Some(b"bogus_XX".to_vec())
        );
        assert_eq!(
            locale.setlocale(Category::Messages, None),
            Some(b"bogus_XX".to_vec())
        );
        assert!(locale.host.attempts.is_empty());
    }

    #[test]
    fn messages_locale_matches_gettext_fixed_buffer_capacity() {
        let mut locale = Libintl::new(FakeHost::new());

        assert_eq!(
            locale.setlocale(Category::Messages, Some(&[b'x'; 64])),
            Some(vec![b'x'; 63])
        );
    }

    #[test]
    fn mapping_tables_are_sorted_and_search_returns_duplicate_ranges() {
        for table in [LANGUAGE_TABLE, COUNTRY_TABLE] {
            assert!(
                table
                    .windows(2)
                    .all(|pair| pair[0].0.as_bytes() <= pair[1].0.as_bytes())
            );
        }
        assert_eq!(
            &LANGUAGE_TABLE[table_range(LANGUAGE_TABLE, b"gd")],
            &[("gd", "Gaelic (Scotland)"), ("gd", "Scottish Gaelic")]
        );
    }

    #[test]
    fn langid_table_is_sorted_for_binary_search() {
        assert!(LANGID_TABLE.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for (_, _, sublanguages) in LANGID_TABLE {
            assert!(sublanguages.windows(2).all(|pair| pair[0].0 < pair[1].0));
        }
    }

    #[test]
    fn names_windows_language_ids_like_gettext() {
        for (langid, name) in [
            (0x0409, "en_US"),
            (0x0407, "de_DE"),
            (0x0416, "pt_BR"),
            (0x0804, "zh_CN"),
            (0x0404, "zh_TW"),
            (0x040a, "es_ES"),
            (0x0c0a, "es_ES@modern"),
            (0x241a, "sr_RS"),
            (0x281a, "sr_RS@cyrillic"),
            (0x141a, "bs_BA"),
            (0x042c, "az_AZ@latin"),
            (0x7c07, "de"),
        ] {
            assert_eq!(locale_name_from_langid(langid), Some(name), "{langid:#06x}");
        }
        for langid in [0x0000, 0x0400, 0x0c00, 0x1000, 0x03ff] {
            assert_eq!(locale_name_from_langid(langid), None, "{langid:#06x}");
        }
    }

    #[test]
    fn display_language_list_ends_at_english() {
        assert_eq!(
            display_language_list([0x0c00, 0x0407, 0x0809, 0x040c]).as_deref(),
            Some("de_DE:en_GB")
        );
        assert_eq!(
            display_language_list([0x0409, 0x0407]).as_deref(),
            Some("en_US")
        );
        assert_eq!(display_language_list([0x1000]), None);
    }
}
