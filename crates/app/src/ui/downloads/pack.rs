//! The Modpack card: what changed in the pack the player follows, ticked as it should be,
//! with the pack author's note beside each. Apply changes the list inside RimStack only; Save
//! still writes it.

use super::Downloads;
use super::screen::text_fill;
use crate::ui::card::Card;
use crate::ui::controls::Toggle;
use crate::ui::field::Field;
use crate::ui::text_field::TextField;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{Btn, Chip, TextSized, btn_width, label};
use crate::words::put;
use crate::workspace::pack::{Look, Setup};
use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, Pixels, Styled, Window,
    div, prelude::FluentBuilder,
};
use rimstack_core::base::error::Error;
use rimstack_core::base::sentence::Sentence;
use rimstack_core::sources::pack::announce::MidSave;
use rimstack_core::sources::pack::plan::{Proposal, Why};
use rimstack_core::{say, say_n};
use std::collections::HashSet;

/// Mods in the pack but not in the list are shown this many at first.
const FIRST_REST: usize = 5;

/// Seconds between looks taken by themselves.
const EVERY: u64 = 30 * 60;

pub(super) struct PackCard {
    busy: bool,
    /// Seconds since 1970 of the last look asked.
    asked_at: u64,
    look: Option<Result<Look, Error>>,
    chosen: HashSet<String>,
    rest_open: bool,
    setup_open: bool,
    collections: Entity<TextField>,
    channel: Entity<TextField>,
    token: Entity<TextField>,
    token_kept: bool,
    said: Option<Sentence>,
}

impl PackCard {
    pub(super) fn new(theme: &Theme, cx: &mut Context<Downloads>) -> Self {
        let field = |cx: &mut Context<Downloads>| {
            let made = cx.new(|cx| TextField::new(theme.body(), cx));
            cx.observe(&made, |_, _, cx| cx.notify()).detach();
            made
        };
        let token = field(cx);
        token.update(cx, |t, _| t.set_masked(true));
        Self {
            busy: false,
            asked_at: 0,
            look: None,
            chosen: HashSet::new(),
            rest_open: false,
            setup_open: false,
            collections: field(cx),
            channel: field(cx),
            token,
            token_kept: false,
            said: None,
        }
    }
}

impl Downloads {
    pub(super) fn check_pack(&mut self, cx: &mut Context<Self>) {
        if self.pack.busy || self.demo {
            return;
        }
        self.pack.busy = true;
        self.pack.asked_at = crate::workspace::now_secs();
        self.pack.said = None;
        let app = super::super::app(cx);
        crate::jobs::run(
            "modpack",
            cx,
            move || app.look_at_pack(),
            |downloads, look, cx| {
                let pack = &mut downloads.pack;
                pack.busy = false;
                pack.chosen = match &look {
                    Ok(look) => look
                        .proposals
                        .iter()
                        .filter(|p| p.chosen)
                        .map(|p| p.workshop_id.clone())
                        .collect(),
                    Err(_) => HashSet::new(),
                };
                pack.look = Some(look);
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Looks again every half hour, unless changes wait to be reviewed: a new look would undo
    /// the player's ticks.
    pub(super) fn pack_tick(&mut self, cx: &mut Context<Self>) {
        let waiting = matches!(&self.pack.look, Some(Ok(look)) if look.proposals.iter().any(|p| p.why != Why::NotInYourList));
        let due = crate::workspace::now_secs().saturating_sub(self.pack.asked_at) >= EVERY;
        if due && !waiting && !self.pack.setup_open {
            self.check_pack(cx);
        }
    }

    fn choose_in_pack(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        match on {
            true => self.pack.chosen.insert(id.to_string()),
            false => self.pack.chosen.remove(id),
        };
        cx.notify();
    }

    fn apply_pack(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(look)) = &self.pack.look else {
            return;
        };
        let app = super::super::app(cx);
        match app.apply_pack(look, &self.pack.chosen) {
            Ok(applied) => {
                if let Some(list) = applied.list {
                    crate::ui::navigate::go(crate::ui::navigate::Go::TakeList(list), cx);
                }
                // Nothing is subscribed to or downloaded from here: the download list asks.
                let (on, off) = (applied.activated, applied.deactivated);
                self.pack.said = Some(match applied.to_download.len() {
                    0 => say!(
                        "{} activated, {} deactivated. Sort the load order, then Save.",
                        on,
                        off
                    ),
                    n => say!(
                        "{} activated, {} deactivated, {} put on the download list: subscribe to them or download them with SteamCMD there, and the next look offers them again once they are in. Sort the load order, then Save.",
                        on,
                        off,
                        n
                    ),
                });
                self.pack.look = None;
                self.pack.chosen.clear();
            }
            Err(e) => self.pack.said = Some(e.sentence().clone()),
        }
        cx.notify();
    }

    fn open_pack_setup(&mut self, cx: &mut Context<Self>) {
        let app = super::super::app(cx);
        let setup = app.pack_setup();
        self.pack.token_kept = app.discord_token_kept();
        let (collections, channel) = (setup.collections.join(" "), setup.discord_channel);
        self.pack
            .collections
            .update(cx, |f, cx| f.set_text(&collections, cx));
        self.pack
            .channel
            .update(cx, |f, cx| f.set_text(&channel, cx));
        self.pack.token.update(cx, |f, cx| f.set_text("", cx));
        self.pack.setup_open = true;
        cx.notify();
    }

    fn save_pack_setup(&mut self, cx: &mut Context<Self>) {
        let app = super::super::app(cx);
        let collections: Vec<String> = self
            .pack
            .collections
            .read(cx)
            .text()
            .split_whitespace()
            .map(String::from)
            .collect();
        let setup = Setup {
            collections,
            discord_channel: self.pack.channel.read(cx).text().trim().to_string(),
        };
        let token = self.pack.token.read(cx).text().trim().to_string();
        let mut problem = app
            .set_pack_setup(&setup)
            .err()
            .map(|e| e.sentence().clone());
        if !token.is_empty() {
            problem = problem.or(app.set_discord_token(&token).err());
        }
        if setup.discord_channel.is_empty() && self.pack.token_kept {
            problem = problem.or(app.set_discord_token("").err());
        }
        self.pack.token.update(cx, |f, cx| f.set_text("", cx));
        match problem {
            Some(problem) => self.pack.said = Some(problem),
            None => {
                self.pack.setup_open = false;
                self.check_pack(cx);
            }
        }
        cx.notify();
    }

    fn pack_row(
        &self,
        theme: &Theme,
        at: usize,
        p: &Proposal,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let id = p.workshop_id.clone();
        let on = self.pack.chosen.contains(&id);
        let title = p.title.clone().unwrap_or_else(|| id.clone());
        let link = format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}");
        let mid_save = match p.mid_save() {
            MidSave::Safe => Some((say!("Safe mid-save"), c.ok)),
            MidSave::Unsafe => Some((say!("Not safe mid-save"), c.err)),
            MidSave::NotSaid => None,
        };
        let note = p
            .announcement
            .as_ref()
            .map(|a| a.note.clone())
            .filter(|n| !n.is_empty());
        let flip = cx.listener(move |d, on: &bool, _, cx| d.choose_in_pack(&id, *on, cx));
        let head = div()
            .flex()
            .items_center()
            .gap(theme::GAP_LARGE)
            .child(
                Toggle::new(("pack-pick", at), on, title.clone())
                    .silent()
                    .on_flip(move |on, window, cx| flip(&on, window, cx)),
            )
            .child(text_fill(theme, theme.body(), c.ink, title.clone()))
            .child(Chip::new(p.collection.clone()))
            .when(p.adds() && !p.installed, |d| {
                d.child(
                    Chip::new(put(&say!("Not installed")))
                        .tone(c.warn)
                        .icon("download"),
                )
            })
            .when_some(mid_save, |d, (said, tone)| {
                d.child(Chip::new(put(&said)).tone(tone))
            })
            .child(
                Btn::new(("pack-link", at), "")
                    .spoken(put(&say!("Show {}", title)))
                    .tip(put(&say!("The mod's page on the Workshop.")))
                    .icon("external-link")
                    .on_click(move |_, _, cx| cx.open_url(&link)),
            );
        div()
            .flex()
            .flex_col()
            .gap(theme::GAP_HAIR)
            .child(head)
            .when_some(note, |d, note| {
                d.child(
                    div()
                        .pl(theme.sized(38.) + theme::GAP_LARGE)
                        .sized_text(theme, theme.small())
                        .text_color(c.ink2)
                        .child(note),
                )
            })
            .into_any_element()
    }

    fn pack_group(
        &self,
        theme: &Theme,
        heading: Sentence,
        rows: &[(usize, &Proposal)],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = &theme.colours;
        if rows.is_empty() {
            return Vec::new();
        }
        let mut body = vec![
            div()
                .flex()
                .gap(theme::GAP)
                .pt(theme::GAP)
                .child(
                    label(theme, theme.small(), c.ink2, put(&heading)).font_weight(theme.semibold),
                )
                .child(label(theme, theme.small(), c.ink3, rows.len().to_string()))
                .into_any_element(),
        ];
        body.extend(rows.iter().map(|(at, p)| self.pack_row(theme, *at, p, cx)));
        body
    }

    fn pack_setup_body(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = &theme.colours;
        let line = |text: Sentence| {
            div()
                .sized_text(theme, theme.small())
                .text_color(c.ink2)
                .child(put(&text))
                .into_any_element()
        };
        let token_placeholder = match self.pack.token_kept {
            true => put(&say!("A token is kept; type a new one to replace it")),
            false => put(&say!("Your own bot's token")),
        };
        vec![
            line(say!(
                "The pack's Workshop collections, by link or id; collections inside them are read too."
            )),
            Field {
                id: "pack-collections",
                text: &self.pack.collections,
                icon: "link",
                placeholder: put(&say!("Collection links or ids")),
                found: None,
                keys: None,
            }
            .render(theme, window, cx)
            .into_any_element(),
            line(say!(
                "Optional: the author's notes, such as whether a change is safe mid-save, from Discord. Follow the pack's announcement channel into a server of your own, add your own bot there, then give the channel's id and the bot's token. Leave the channel empty to read the collections only."
            )),
            Field {
                id: "pack-channel",
                text: &self.pack.channel,
                icon: "list",
                placeholder: put(&say!("Discord channel id")),
                found: None,
                keys: None,
            }
            .render(theme, window, cx)
            .into_any_element(),
            Field {
                id: "pack-token",
                text: &self.pack.token,
                icon: "plug",
                placeholder: token_placeholder,
                found: None,
                keys: None,
            }
            .render(theme, window, cx)
            .into_any_element(),
            line(say!(
                "The token is kept in the system's credential store, never in a file."
            )),
            div()
                .flex()
                .gap(theme::GAP)
                .child(
                    Btn::new("pack-setup-save", put(&say!("Save")))
                        .primary()
                        .on_click(cx.listener(|d, _, _, cx| d.save_pack_setup(cx))),
                )
                .child(
                    Btn::new("pack-setup-cancel", put(&say!("Cancel"))).on_click(cx.listener(
                        |d, _, _, cx| {
                            d.pack.setup_open = false;
                            cx.notify();
                        },
                    )),
                )
                .into_any_element(),
        ]
    }

    pub(super) fn pack_card(
        &self,
        theme: &Theme,
        width: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &theme.colours;
        let mut actions: (Vec<AnyElement>, Pixels) = (Vec::new(), Pixels::ZERO);
        let mut body: Vec<AnyElement> = Vec::new();
        let mut note = match self.pack.said {
            Some(_) => String::new(),
            None => put(&say!("Never checked")),
        };
        let ticked = self.pack.chosen.len();
        if let Some(said) = &self.pack.said {
            body.push(
                div()
                    .sized_text(theme, theme.small())
                    .text_color(c.ink2)
                    .child(put(said))
                    .into_any_element(),
            );
        }
        if self.pack.setup_open {
            body.extend(self.pack_setup_body(theme, window, cx));
        } else {
            match &self.pack.look {
                _ if self.pack.busy => note = put(&say!("Asking Steam…")),
                None => {}
                Some(Err(e)) => {
                    note = put(&say!("Not checked"));
                    body.push(
                        Chip::new(put(e.sentence()))
                            .tone(c.err)
                            .icon("circle-alert")
                            .into_any_element(),
                    );
                }
                Some(Ok(look)) => {
                    let wanted = look
                        .proposals
                        .iter()
                        .filter(|p| p.why != Why::NotInYourList)
                        .count();
                    note = match wanted {
                        0 => put(&say!("Up to date")),
                        n => put(&say_n!(n, "{} change", "{} changes")),
                    };
                    if let Some(problem) = &look.discord_problem {
                        body.push(
                            Chip::new(put(&say!("Discord: {}", put(problem))))
                                .tone(c.warn)
                                .icon("circle-alert")
                                .into_any_element(),
                        );
                    }
                    if look.first {
                        body.push(
                            div()
                                .sized_text(theme, theme.small())
                                .text_color(c.ink2)
                                .child(put(&say!("A first look: only changes announced in the past week are ticked. Later looks compare with this one.")))
                                .into_any_element(),
                        );
                    }
                    let of = |why: Why| -> Vec<(usize, &Proposal)> {
                        look.proposals
                            .iter()
                            .enumerate()
                            .filter(|(_, p)| p.why == why)
                            .collect()
                    };
                    body.extend(self.pack_group(
                        theme,
                        say!("Left the pack"),
                        &of(Why::LeftThePack),
                        cx,
                    ));
                    body.extend(self.pack_group(
                        theme,
                        say!("New in the pack"),
                        &of(Why::NewInPack),
                        cx,
                    ));
                    let rest = of(Why::NotInYourList);
                    let shown = match self.pack.rest_open {
                        true => rest.len(),
                        false => FIRST_REST.min(rest.len()),
                    };
                    body.extend(self.pack_group(
                        theme,
                        say!("In the pack, not in your list"),
                        &rest[..shown],
                        cx,
                    ));
                    if rest.len() > FIRST_REST {
                        body.push(super::more(
                            "pack-rest-more",
                            self.pack.rest_open,
                            rest.len(),
                            FIRST_REST,
                            cx,
                            |d, cx| {
                                d.pack.rest_open = !d.pack.rest_open;
                                cx.notify();
                            },
                        ));
                    }
                    let apply = put(&say!("Apply"));
                    actions.1 += btn_width(window, theme, &apply, true, false);
                    actions.0.push(
                        Btn::new("pack-apply", apply)
                            .icon("check")
                            .tip(put(&say!("Changes the load order inside RimStack, and puts the mods not installed on the download list. Nothing reaches the game before Save.")))
                            .primary_if(ticked > 0)
                            .on_click(cx.listener(|d, _, _, cx| d.apply_pack(cx)))
                            .into_any_element(),
                    );
                }
            }
            let check = put(&say!("Check now"));
            actions.1 += btn_width(window, theme, &check, true, false);
            actions.0.push(
                Btn::new("pack-check", check)
                    .icon("refresh-cw")
                    .primary_if(self.pack.look.is_none())
                    .enabled(!self.pack.busy)
                    .on_click(cx.listener(|d, _, _, cx| d.check_pack(cx)))
                    .into_any_element(),
            );
            let setup = put(&say!("Set up"));
            actions.1 += btn_width(window, theme, &setup, true, false) + theme::GAP * 2.;
            actions.0.push(
                Btn::new("pack-setup", setup)
                    .icon("settings")
                    .on_click(cx.listener(|d, _, _, cx| d.open_pack_setup(cx)))
                    .into_any_element(),
            );
        }
        let fold = cx.listener(|d, _, _, cx| d.fold("downloads-pack", cx));
        Card::new("pack", put(&say!("Modpack")))
            .note(note)
            .folds(self.is_folded("downloads-pack", false), fold)
            .actions(actions.0, actions.1)
            .body(body)
            .render(theme, Some((width, window)))
            .into_any_element()
    }
}
