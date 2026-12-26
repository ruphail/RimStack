//! Nothing is run to classify a mod.

use crate::mods::list::Category;
use crate::rimworld::code::Facts;
use crate::rimworld::made::Made;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kinds {
    pub defs: bool,
    pub patches: bool,
    pub assemblies: bool,
    pub textures: bool,
    pub languages: bool,
    /// How many of the game's textures it has its own of; 0 unless those are most of its own.
    pub retextured: usize,
    /// How many sounds and songs it brings; 0 unless it is mostly those.
    pub sounds: usize,
    /// `None` for a mod with code, for one that adds something to the game, and until it is read.
    pub made: Option<Made>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Standing {
    pub official: bool,
    pub before_game: bool,
    pub dependents: usize,
    /// Its About names another mod — not the game or a DLC — it depends on or loads after.
    pub translates_another: bool,
}

pub fn classify(kinds: Kinds, facts: &Facts, standing: Standing) -> Category {
    if standing.official {
        return Category::Game;
    }
    if standing.before_game {
        return Category::Loaders;
    }
    if standing.dependents >= 2 {
        return Category::Libraries;
    }
    if kinds.languages
        && standing.translates_another
        && kinds.sounds == 0
        && !kinds.defs
        && !kinds.assemblies
        && !kinds.patches
        && !kinds.textures
    {
        return Category::Translations;
    }
    // A window's few icons may all be the game's too: there is more code than pictures then.
    if kinds.retextured > facts.types + facts.patches {
        return Category::Textures;
    }
    if kinds.sounds > facts.at_work() {
        return Category::Sound;
    }
    if let Some(made) = kinds.made {
        return mostly(made);
    }
    if facts.is_interface() {
        return Category::Interface;
    }
    if facts.content > 0 || facts.is_mostly_defs() {
        return Category::Content;
    }
    let has_code = facts.types > 0;
    if has_code && kinds.textures && facts.at_work() == 0 {
        return Category::Textures;
    }
    if has_code && !facts.is_picture() {
        return Category::Tweaks;
    }
    if kinds.defs || kinds.assemblies {
        Category::Content
    } else if kinds.textures {
        Category::Textures
    } else if kinds.patches {
        Category::Patches
    } else {
        Category::Content
    }
}

fn mostly(made: Made) -> Category {
    if made.pictures > made.patches {
        Category::Textures
    } else if made.patches > made.defs {
        Category::Tweaks
    } else if made.on_interface * 2 > made.defs {
        Category::Interface
    } else {
        Category::Content
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: Kinds = Kinds {
        defs: false,
        patches: false,
        assemblies: true,
        textures: false,
        languages: false,
        retextured: 0,
        sounds: 0,
        made: None,
    };

    fn draws() -> Facts {
        Facts {
            types: 10,
            drawing: 5,
            ..Facts::default()
        }
    }

    #[test]
    fn where_a_mod_stands_comes_before_what_it_holds() {
        let none = Facts::default();
        let official = Standing {
            official: true,
            before_game: true,
            dependents: 9,
            ..Standing::default()
        };
        assert_eq!(classify(CODE, &draws(), official), Category::Game);
        let loader = Standing {
            before_game: true,
            dependents: 900,
            ..Standing::default()
        };
        assert_eq!(classify(CODE, &none, loader), Category::Loaders);
        let needed = Standing {
            dependents: 2,
            ..Standing::default()
        };
        assert_eq!(classify(CODE, &draws(), needed), Category::Libraries);
        let once = Standing {
            dependents: 1,
            ..Standing::default()
        };
        assert_eq!(classify(CODE, &draws(), once), Category::Interface);
    }

    #[test]
    fn what_a_mod_adds_to_the_game_comes_before_its_code() {
        let alone = Standing::default();
        let with_defs = Kinds { defs: true, ..CODE };
        assert_eq!(classify(with_defs, &draws(), alone), Category::Interface);
        let adds = Facts {
            content: 20,
            ..draws()
        };
        assert_eq!(classify(with_defs, &adds, alone), Category::Content);
        let songs = |unasked| Facts {
            types: 12,
            patches: 2,
            on_playing: 2,
            unasked,
            ..Facts::default()
        };
        assert_eq!(classify(with_defs, &songs(15), alone), Category::Content);
        assert_eq!(classify(with_defs, &songs(14), alone), Category::Tweaks);
    }

    #[test]
    fn code_that_changes_how_the_game_plays_is_a_tweak_however_little_it_is() {
        let alone = Standing::default();
        let one_patch = Facts {
            types: 2,
            patches: 1,
            on_playing: 1,
            ..Facts::default()
        };
        assert_eq!(classify(CODE, &one_patch, alone), Category::Tweaks);
        let with_defs = Kinds { defs: true, ..CODE };
        assert_eq!(classify(with_defs, &one_patch, alone), Category::Tweaks);
        let seen_to_do_nothing = Facts {
            on_playing: 0,
            ..one_patch
        };
        assert_eq!(classify(CODE, &seen_to_do_nothing, alone), Category::Tweaks);
        let with_textures = Kinds {
            textures: true,
            ..CODE
        };
        assert_eq!(
            classify(with_textures, &seen_to_do_nothing, alone),
            Category::Textures
        );
        assert_eq!(classify(with_textures, &one_patch, alone), Category::Tweaks);
        let effects = Facts {
            on_picture: 1,
            ..one_patch
        };
        assert_eq!(classify(CODE, &effects, alone), Category::Content);
    }

    #[test]
    fn a_mod_of_the_game_s_textures_is_textures_unless_it_is_more_code() {
        let alone = Standing::default();
        let retextured = |retextured| Kinds {
            defs: true,
            textures: true,
            retextured,
            ..CODE
        };
        assert_eq!(
            classify(retextured(40), &draws(), alone),
            Category::Textures
        );
        assert_eq!(
            classify(retextured(5), &draws(), alone),
            Category::Interface
        );
    }

    #[test]
    fn a_mod_of_sounds_is_sound_unless_its_code_does_more() {
        let alone = Standing::default();
        let plays = Facts {
            types: 12,
            patches: 2,
            on_playing: 2,
            ..Facts::default()
        };
        let with = |sounds| Kinds { sounds, ..CODE };
        assert_eq!(classify(with(3), &plays, alone), Category::Sound);
        assert_eq!(classify(with(2), &plays, alone), Category::Tweaks);
        let songs = Kinds {
            defs: true,
            sounds: 80,
            ..Kinds::default()
        };
        assert_eq!(classify(songs, &Facts::default(), alone), Category::Sound);
    }

    #[test]
    fn a_mod_without_code_is_what_it_has_most_of() {
        let of = |pictures, defs, on_interface, patches| {
            let made = Made {
                pictures,
                defs,
                on_interface,
                patches,
            };
            let kinds = Kinds {
                defs: true,
                patches: true,
                made: Some(made),
                ..Kinds::default()
            };
            classify(kinds, &Facts::default(), Standing::default())
        };
        assert_eq!(of(49, 15, 0, 11), Category::Textures);
        assert_eq!(of(85, 548, 0, 0), Category::Textures);
        assert_eq!(of(6, 4, 0, 4887), Category::Tweaks);
        assert_eq!(of(0, 102, 102, 28), Category::Interface);
        assert_eq!(of(0, 102, 51, 28), Category::Content);
        assert_eq!(of(0, 852, 0, 641), Category::Content);
        assert_eq!(of(0, 0, 0, 0), Category::Content);
    }

    #[test]
    fn without_interface_code_the_folders_decide() {
        let (alone, none) = (Standing::default(), Facts::default());
        let only = |defs, patches, assemblies, textures| Kinds {
            defs,
            patches,
            assemblies,
            textures,
            ..Kinds::default()
        };
        assert_eq!(classify(CODE, &none, alone), Category::Content);
        assert_eq!(
            classify(only(true, true, false, true), &none, alone),
            Category::Content
        );
        assert_eq!(
            classify(only(false, true, false, true), &none, alone),
            Category::Textures
        );
        assert_eq!(
            classify(only(false, true, false, false), &none, alone),
            Category::Patches
        );
        assert_eq!(classify(Kinds::default(), &none, alone), Category::Content);
    }

    #[test]
    fn a_mod_of_only_language_files_is_a_translation() {
        let alone = Standing::default();
        let translating = Standing {
            translates_another: true,
            ..Standing::default()
        };
        let none = Facts::default();
        let languages = |kinds: Kinds| Kinds {
            languages: true,
            ..kinds
        };
        assert_eq!(
            classify(languages(Kinds::default()), &none, translating),
            Category::Translations
        );
        assert_eq!(
            classify(languages(Kinds::default()), &none, alone),
            Category::Content
        );
        assert_eq!(
            classify(
                languages(Kinds {
                    assemblies: true,
                    ..Default::default()
                }),
                &none,
                translating
            ),
            Category::Content
        );
        assert_eq!(
            classify(
                languages(Kinds {
                    textures: true,
                    ..Default::default()
                }),
                &none,
                translating
            ),
            Category::Textures
        );
        assert_eq!(
            classify(
                languages(Kinds {
                    sounds: 5,
                    ..Default::default()
                }),
                &none,
                translating
            ),
            Category::Sound
        );
        let needed = Standing {
            dependents: 2,
            ..Standing::default()
        };
        assert_eq!(
            classify(languages(Kinds::default()), &none, needed),
            Category::Libraries
        );
    }
}
