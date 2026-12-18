//! The countries' AI objects and the AI files read into them
//! (`docs/spec/ai-production.md` §1; [`dh_data::ai`]).
//!
//! Every country has an AI object ([`crate::Country::ai`]) with the
//! constructor's values (`0x6AFD50`; its file name `minor_default.ai`).
//! When the scenario's country block ends (`0x549520`), its `ai = "file"`
//! is read into it, its `ai = { … }` block is read into it under the name
//! `""`, and without either the file of [`dh_data::ai::choose_ai_file`]
//! (`0x540C10`) is ([`World::load_ai_files`]).
//!
//! A file is read as an overlay ([`World::load_ai_file`], `0x5407F0`): the
//! name is taken first, then, if the file opens, what it says replaces the
//! fields it names, and its `flags` block the country's local flags. An
//! empty name chooses the file anew (as at the start, with the current
//! year). The event command `ai` does this for a country the AI plays
//! (`0x713831`); so does the yearly switch of a country whose file says
//! `switch = yes` ([`World::yearly_ai_switch`], message 0x1A; none of the
//! vanilla files does).
//!
//! The game opens the files as it needs them; here every file under `ai/`
//! is parsed once into [`World::ai_library`] (the mod's over the game's).
//! Not modelled: the `SwitchedAiFilesLogger` log, the messages 0x1B1 /
//! 0x1B2 that send the `upgrade` block's bytes after a load (their
//! handlers are not traced), the per-country flag `[0xDC0F94 + 4·ID]` the
//! yearly switch tests (taken as 0), multiplayer.

use crate::World;
use dh_data::{AiLibrary, Scenario, Vfs};
use std::sync::Arc;

/// The name the country constructor gives the AI file (`0x44608F`).
pub const CONSTRUCTOR_AI_FILE: &str = "minor_default.ai";

impl World {
    /// Parses every AI file the game can load (`ai/**`, the mod's first;
    /// only the mod's with `LoadAiFilesModdirOnly`, `mod[40]`) into
    /// [`World::ai_library`], then gives each country the AI file its
    /// scenario block names or, without one, the one the game chooses for
    /// the start date. Returns load warnings (parse errors, files that do
    /// not open).
    pub fn load_ai_files(&mut self, vfs: &Vfs, scenario: Option<&Scenario>) -> Vec<String> {
        let mut warnings = Vec::new();
        let lib = AiLibrary::load(vfs, self.params.ai_files_moddir_only, &mut warnings);
        let mut out: Vec<String> = warnings.iter().map(ToString::to_string).collect();
        self.ai_library = Arc::new(lib);
        let tags: Vec<String> = self.countries.keys().cloned().collect();
        for tag in tags {
            let key = scenario
                .and_then(|s| s.countries.iter().find(|c| c.tag == tag))
                .and_then(|c| c.raw.get("ai"));
            match key {
                Some(dh_text::Value::Block(b)) => {
                    let c = self.countries.get_mut(&tag).unwrap();
                    c.ai_file.clear();
                    let applied = c.ai.apply(b);
                    if let Some(f) = applied.flags {
                        c.flags = f;
                    }
                    for k in applied.unknown {
                        out.push(format!("{tag}: ai-prefs: unexpected field {k}"));
                    }
                }
                Some(dh_text::Value::Scalar(s)) => {
                    if let Err(e) = self.load_ai_file(&tag, s.as_str()) {
                        out.push(e);
                    }
                }
                None => {
                    if let Err(e) = self.switch_ai_file(&tag) {
                        out.push(e);
                    }
                }
            }
        }
        out
    }

    /// The AI file the game chooses for `tag` now (`0x540C10`) by its
    /// game ID ([`World::country_id`]): see [`dh_data::ai::choose_ai_file`].
    pub fn choose_ai_file(&self, tag: &str) -> String {
        self.ai_library
            .choose(tag, self.date.year, Some(self.country_id(tag)))
    }

    /// Reads the AI file the game chooses for `tag` now into its AI object
    /// (`0x540C10` → `0x5407F0`).
    pub fn switch_ai_file(&mut self, tag: &str) -> Result<(), String> {
        let name = self.choose_ai_file(tag);
        self.load_ai_file(tag, &name)
    }

    /// Reads AI file `name` (relative to `ai/`) into the AI object of `tag`
    /// over what it holds (`0x5407F0`); an empty name chooses the file
    /// ([`World::switch_ai_file`]). The name is the country's even when
    /// the file does not open, which is the error.
    pub fn load_ai_file(&mut self, tag: &str, name: &str) -> Result<(), String> {
        if !self.countries.contains_key(tag) {
            return Ok(());
        }
        let name = name.trim();
        if name.is_empty() {
            return self.switch_ai_file(tag);
        }
        let lib = self.ai_library.clone();
        let c = self.countries.get_mut(tag).unwrap();
        c.ai_file = name.to_owned();
        let Some(root) = lib.get(name) else {
            return Err(format!("Can't open 'ai/{name}' for {tag}"));
        };
        let applied = c.ai.apply(root);
        if let Some(f) = applied.flags {
            c.flags = f;
        }
        match applied.unknown.as_slice() {
            [] => Ok(()),
            keys => Err(format!("ai/{name}: unexpected fields {keys:?}")),
        }
    }

    /// The event command `ai` for `tag` (`0x713831`): only a country the
    /// AI plays reads the file. Whether `tag` is one.
    pub fn exec_ai_command(&mut self, tag: &str, name: &str) -> bool {
        if self.player.as_deref() == Some(tag) {
            return false;
        }
        let _ = self.load_ai_file(tag, name);
        true
    }

    /// The yearly message (0x1A, `0x4860D0`) of each country the AI plays:
    /// with `switch = yes` it reads the newest `<TAG>_<year>.ai` (or the
    /// fallback) over its AI object. Call it on 1 January.
    pub fn yearly_ai_switch(&mut self) {
        let tags: Vec<String> = self
            .countries
            .iter()
            .filter(|(t, c)| c.ai.switch && self.player.as_deref() != Some(t.as_str()))
            .map(|(t, _)| t.clone())
            .collect();
        for tag in tags {
            let _ = self.switch_ai_file(&tag);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Country;
    use dh_data::GameDate;

    fn world() -> World {
        let mut w = World::empty(GameDate::new(1938, 3, 1));
        for t in ["GER", "HOL"] {
            w.countries.insert(t.into(), Country::new(t));
        }
        let mut lib = AiLibrary::default();
        lib.insert(
            "ger_1936.ai",
            "war = 10 military = { infantry = 50 armor = 50 } flags = { a = 1 }",
        );
        lib.insert("ger_1938.ai", "war = 20");
        lib.insert("switch/GER_X.ai", "military = { max_batch_war = 99 }");
        lib.insert("default.ai", "war = 30");
        lib.insert("minor_default.ai", "war = 40");
        w.ai_library = Arc::new(lib);
        w
    }

    #[test]
    fn the_start_and_switches_overlay() {
        let mut w = world();
        assert_eq!(w.countries["GER"].ai_file, CONSTRUCTOR_AI_FILE);
        // 1936 back from 1938 would do, but 1938 is newer.
        assert_eq!(w.choose_ai_file("GER"), "GER_1938.ai");
        assert_eq!(w.choose_ai_file("HOL"), "minor_default.ai");
        w.load_ai_file("GER", "ger_1936.ai").unwrap();
        w.countries
            .get_mut("GER")
            .unwrap()
            .flags
            .insert("b".into(), 1);
        // An overlay keeps what the file lacks.
        w.exec_ai_command("GER", "switch\\ger_x.ai");
        let c = &w.countries["GER"];
        assert_eq!(c.ai_file, "switch\\ger_x.ai");
        assert_eq!((c.ai.war, c.ai.military.max_batch_war), (10, 99));
        assert_eq!(c.ai.military.division(5), 50.0);
        assert_eq!(c.flags.len(), 2, "no flags block: kept");
        // An empty name chooses anew.
        w.exec_ai_command("GER", "");
        let c = &w.countries["GER"];
        assert_eq!((c.ai_file.as_str(), c.ai.war), ("GER_1938.ai", 20));
        // A file that does not open: the name changes, nothing else.
        assert!(w.load_ai_file("GER", "nope.ai").is_err());
        let c = &w.countries["GER"];
        assert_eq!((c.ai_file.as_str(), c.ai.war), ("nope.ai", 20));
        // A file with flags replaces them.
        w.load_ai_file("GER", "ger_1936.ai").unwrap();
        assert_eq!(w.countries["GER"].flags.len(), 1);
        // A human's country ignores the command.
        w.player = Some("GER".into());
        assert!(!w.exec_ai_command("GER", "default.ai"));
        assert_eq!(w.countries["GER"].ai.war, 10);
    }

    #[test]
    fn yearly_switch_only_with_switch_yes() {
        let mut w = world();
        w.load_ai_file("HOL", "minor_default.ai").unwrap();
        w.yearly_ai_switch();
        assert_eq!(w.countries["HOL"].ai.war, 40);
        let mut lib = (*w.ai_library).clone();
        lib.insert("HOL_1938.ai", "war = 1");
        lib.insert("minor_default.ai", "war = 40 switch = yes");
        w.ai_library = Arc::new(lib);
        w.load_ai_file("HOL", "minor_default.ai").unwrap();
        w.yearly_ai_switch();
        assert_eq!(w.countries["HOL"].ai_file, "HOL_1938.ai");
        assert_eq!(w.countries["HOL"].ai.war, 1);
    }
}
