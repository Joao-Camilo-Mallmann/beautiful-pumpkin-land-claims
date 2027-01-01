//! The texts players read, one file per language (`claims/lang`), and which one each player gets. Plain Rust.
//! A server adds a language, or changes a text, with a file of its own: `plugins/data/claims/lang/<code>.toml`.
use std::collections::BTreeMap;
use std::fmt::Display;
use std::sync::Arc;

/// Has every text: what another language lacks is taken from here.
const ENGLISH: &str = "en";
const BUILT_IN: &[(&str, &str)] = &[
    (ENGLISH, include_str!("../lang/en.toml")),
    ("pt_br", include_str!("../lang/pt_br.toml")),
    ("es", include_str!("../lang/es.toml")),
    ("th", include_str!("../lang/th.toml")),
];

type Texts = BTreeMap<String, String>;

/// One language, complete.
#[derive(Clone, Debug, PartialEq)]
pub struct Lang(Arc<Texts>);

impl Lang {
    /// A text without anything to fill in.
    pub fn s(&self, key: &str) -> String {
        self.0.get(key).map_or_else(|| key.to_owned(), Clone::clone)
    }

    /// A text with its `{names}` filled in. In one pass: a value with braces in it is not looked at again.
    pub fn t(&self, key: &str, values: &[(&str, &dyn Display)]) -> String {
        let Some(mut rest) = self.0.get(key).map(String::as_str) else { return key.to_owned() };
        let mut out = String::with_capacity(rest.len() + 16);
        while let Some((before, from)) = rest.split_once('{') {
            out.push_str(before);
            match from.split_once('}').and_then(|(name, after)| Some((values.iter().find(|(n, _)| *n == name)?.1, after))) {
                Some((value, after)) => {
                    out.push_str(&value.to_string());
                    rest = after;
                }
                None => {
                    out.push('{');
                    rest = from;
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// 12379 as `12,379` or `12.379`.
    pub fn num(&self, n: i64) -> String {
        let digits = n.unsigned_abs().to_string();
        let mut out = String::from(if n < 0 { "-" } else { "" });
        for (i, d) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                out.push_str(&self.s("thousands"));
            }
            out.push(d);
        }
        out
    }
}

/// `pt-BR` as `pt_br`.
fn code_of(name: &str) -> String {
    name.trim().to_lowercase().replace('-', "_")
}

fn base_of(code: &str) -> &str {
    code.split('_').next().unwrap_or(code)
}

/// Every language there is, and the one the server chose.
pub struct Langs {
    all: BTreeMap<String, Lang>,
    /// `None` = each player gets the language of their game.
    fixed: Option<Lang>,
}

impl Langs {
    /// `setting` is `language` of the config: `auto` or a code. `files` are the files of the server: code and content.
    /// Also says what is wrong with them, for the log.
    pub fn new(setting: &str, files: &[(String, String)]) -> (Self, Vec<String>) {
        let mut said = Vec::new();
        let english: Texts = toml::from_str(BUILT_IN[0].1).unwrap_or_default();
        let mut all = BTreeMap::from([(ENGLISH.to_owned(), Lang(Arc::new(english.clone())))]);
        let built_in = BUILT_IN[1..].iter().map(|(code, text)| ((*code).to_owned(), *text, false));
        for (code, text, own) in built_in.chain(files.iter().map(|(code, text)| (code_of(code), text.as_str(), true))) {
            let texts: Texts = match toml::from_str(text) {
                Ok(texts) => texts,
                Err(e) => {
                    said.push(format!("lang/{code}.toml was not read: {e}"));
                    continue;
                }
            };
            if own {
                let unknown: Vec<&str> = texts.keys().filter(|k| !english.contains_key(*k)).map(String::as_str).collect();
                if !unknown.is_empty() {
                    said.push(format!("lang/{code}.toml has texts the plugin does not know: {}", unknown.join(", ")));
                }
            }
            // On top of the nearest language there is already: a file for `pt_pt` only has to say what differs from `pt_br`
            let mut whole = find(&all, &code).map_or_else(|| english.clone(), |near| (*near.0).clone());
            whole.extend(texts.into_iter().filter(|(k, _)| english.contains_key(k)));
            all.insert(code, Lang(Arc::new(whole)));
        }
        let setting = code_of(setting);
        let fixed = if setting.is_empty() || setting == "auto" {
            None
        } else {
            let found = find(&all, &setting).cloned();
            if found.is_none() {
                said.push(format!("language = \"{setting}\" in config.toml: there is no such language, English is used. There are: {}", all.keys().cloned().collect::<Vec<_>>().join(", ")));
            }
            Some(found.unwrap_or_else(|| all[ENGLISH].clone()))
        };
        (Self { all, fixed }, said)
    }

    /// For the player whose game is in this language (`pt_br`, `en_us`...).
    pub fn of(&self, locale: &str) -> Lang {
        self.fixed.clone().or_else(|| find(&self.all, &code_of(locale)).cloned()).unwrap_or_else(|| self.all[ENGLISH].clone())
    }

    /// For who has no game: the console and the other plugins.
    pub fn server(&self) -> Lang {
        self.of(ENGLISH)
    }
}

/// This language, or else the same one of another country.
fn find<'a>(all: &'a BTreeMap<String, Lang>, code: &str) -> Option<&'a Lang> {
    let base = base_of(code);
    all.get(code).or_else(|| all.get(base)).or_else(|| all.iter().find(|(c, _)| base_of(c) == base).map(|(_, lang)| lang))
}

#[cfg(test)]
pub fn built_in(code: &str) -> Lang {
    Langs::new(code, &[]).0.server()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn file(code: &str) -> Texts {
        toml::from_str(BUILT_IN.iter().find(|(c, _)| *c == code).unwrap().1).unwrap()
    }

    fn names(text: &str) -> BTreeSet<&str> {
        text.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(n, _)| n).collect()
    }

    /// The command behind each button.
    fn buttons(text: &str) -> Vec<&str> {
        text.split("[[").skip(1).filter_map(|p| p.split_once("]]")?.0.split('|').nth(1)).collect()
    }

    #[test]
    fn languages_have_the_same_texts_values_and_buttons() {
        let english = file("en");
        for (code, _) in BUILT_IN {
            let texts = file(code);
            // Thai is what the original plugin had
            if *code != "th" {
                assert_eq!(english.keys().collect::<Vec<_>>(), texts.keys().collect::<Vec<_>>(), "{code}");
            }
            for (key, text) in &texts {
                let model = english.get(key).unwrap_or_else(|| panic!("{code}: {key} is not a text"));
                assert_eq!(names(text), names(model), "{code}: {key}");
                if *code != "th" {
                    assert_eq!(buttons(text), buttons(model), "{code}: {key}");
                }
            }
        }
    }

    #[test]
    fn every_command_shown_exists() {
        for (code, _) in BUILT_IN {
            for (key, text) in file(code) {
                for after in text.split("/claim ").skip(1) {
                    let word: String = after.chars().take_while(char::is_ascii_alphabetic).collect();
                    assert!(word.is_empty() || crate::land::WORDS.contains(&word.as_str()), "{code}: {key}: /claim {word}");
                }
            }
        }
    }

    /// A key with a typing error would only be seen by a player.
    #[test]
    fn the_code_uses_the_texts_there_are() {
        let english = file("en");
        let code = [
            include_str!("land.rs"), include_str!("plugin/mod.rs"), include_str!("plugin/commands.rs"), include_str!("plugin/events.rs"),
            include_str!("plugin/tool.rs"), include_str!("plugin/visual.rs"),
        ]
        .concat();
        let mut used = BTreeSet::from(["thousands".to_owned()]);
        for call in [".s(\"", ".t(\""] {
            used.extend(code.split(call).skip(1).filter_map(|p| p.split_once('"')).map(|(key, _)| key.to_owned()));
        }
        used.extend(english.keys().filter(|k| code.contains(&format!("\"{k}\""))).cloned());
        used.extend(crate::land::animals().map(|kind| format!("animal-{kind}")));
        let there: BTreeSet<String> = english.keys().cloned().collect();
        assert_eq!(used.difference(&there).collect::<Vec<_>>(), Vec::<&String>::new(), "used, not written");
        assert_eq!(there.difference(&used).collect::<Vec<_>>(), Vec::<&String>::new(), "written, not used");
    }

    #[test]
    fn each_player_gets_the_language_of_their_game() {
        let (langs, said) = Langs::new("auto", &[]);
        assert!(said.is_empty());
        let bar = |locale: &str| langs.of(locale).s("short-big");
        assert_eq!(bar("en_us"), "Too big");
        assert_eq!(bar("pt_br"), "Grande demais");
        assert_eq!(bar("pt_pt"), "Grande demais");
        assert_eq!(bar("es_mx"), "Demasiado grande");
        assert_eq!(bar("de_de"), "Too big");
        assert_eq!(bar(""), "Too big");
        assert_eq!(langs.server().s("short-big"), "Too big");
        // Thai has no text for this one
        assert_eq!(langs.of("th_th").s("borders-disabled"), langs.of("en_us").s("borders-disabled"));
    }

    #[test]
    fn the_server_can_choose_one_for_all() {
        let (langs, said) = Langs::new("pt-BR", &[]);
        assert!(said.is_empty());
        assert_eq!(langs.of("en_us").s("short-big"), "Grande demais");
        assert_eq!(langs.server().s("short-big"), "Grande demais");
        let (langs, said) = Langs::new("klingon", &[]);
        assert_eq!(said.len(), 1);
        assert_eq!(langs.of("pt_br").s("short-big"), "Too big");
    }

    #[test]
    fn a_server_can_add_a_language_or_change_a_text() {
        let own = |code: &str, text: &str| (code.to_owned(), text.to_owned());
        let files = [own("fr", "short-big = \"Trop grand\"\nnope = \"?\""), own("PT-PT", "short-big = \"Demasiado grande\""), own("en", "short-big = \"Huge\""), own("it", "short-big = ")];
        let (langs, said) = Langs::new("auto", &files);
        assert_eq!(langs.of("fr_ca").s("short-big"), "Trop grand");
        assert_eq!(langs.of("fr_fr").s("short-world"), "World not allowed");
        assert_eq!(langs.of("pt_pt").s("short-world"), "Mundo bloqueado");
        assert_eq!(langs.of("pt_br").s("short-big"), "Grande demais");
        assert_eq!(langs.of("en_gb").s("short-big"), "Huge");
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].contains("nope") && said[1].contains("it.toml"), "{said:?}");
    }

    #[test]
    fn values_are_filled_in_once() {
        let l = built_in("en");
        assert_eq!(l.t("short-overlaps", &[("who", &"{n}")]), "Overlaps {n}");
        assert_eq!(l.t("short-overlaps", &[]), "Overlaps {who}");
        assert_eq!(l.num(-1_234_567), "-1,234,567");
        assert_eq!(built_in("pt_br").num(12_379), "12.379");
        assert_eq!(l.num(999), "999");
    }
}
