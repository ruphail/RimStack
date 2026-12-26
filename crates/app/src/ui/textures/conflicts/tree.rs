use super::ConflictsView;
use crate::ui::rows::{bar, rows};
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{TextSized, icon, label};
use crate::words::count;
use crate::words::put;
use crate::workspace::textures::Row;
use crate::workspace::textures::conflict_list::{ConflictList, State};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, WeakEntity, div, img, prelude::FluentBuilder, px,
};
use rimstack_core::say;
use std::rc::Rc;

/// The path the folders list an entry under: a set by its name without the side.
pub(super) fn name_of(list: &ConflictList, entry: usize) -> String {
    list.entries[entry]
        .item
        .key
        .trim_end_matches('*')
        .to_string()
}

impl ConflictsView {
    fn row_height(theme: &Theme) -> Pixels {
        theme.line(theme.body()) + theme.line(theme.small()) + theme::GAP_TINY * 2.
    }

    fn tops(&self, theme: &Theme) -> Rc<[Pixels]> {
        let (texture, folder) = (Self::row_height(theme), theme.row());
        let mut top = px(0.);
        let heights = self.rows.iter().map(|row| match row {
            Row::Texture { .. } => texture,
            Row::Folder { .. } => folder,
        });
        std::iter::once(top)
            .chain(heights.map(|height| {
                top += height;
                top
            }))
            .collect()
    }

    /// Why to look at an entry, the one icon its row shows.
    pub(super) fn marked(&self, list: &ConflictList, entry: usize) -> Option<&'static str> {
        let faint = self.faint.clone();
        let faint = move |t: usize, v: usize| faint.as_ref().map(|f| f[t][v]);
        let shown = &list.entries[entry];
        if matches!(shown.state, State::Changed(_)) {
            Some("refresh-cw")
        } else if list.sizes_differ(entry) || list.faint(entry, &faint) == Some(true) {
            Some("triangle-alert")
        } else if shown.overridden {
            Some("pencil")
        } else {
            None
        }
    }

    pub(super) fn tree(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(list) = self.list.clone() else {
            return div().flex_1().into_any_element();
        };
        if self.listed.is_empty() {
            let said = match list.entries.is_empty() {
                true => say!("No conflicts"),
                false => say!("No texture matches these filters"),
            };
            return div()
                .flex_1()
                .p(theme::GAP_LARGE)
                .child(label(theme, theme.body(), theme.colours.ink3, put(&said)))
                .into_any_element();
        }
        let (laid, listed) = (self.rows.clone(), self.listed.clone());
        let marks: Rc<Vec<Option<&'static str>>> =
            Rc::new(listed.iter().map(|&e| self.marked(&list, e)).collect());
        let (chosen, me, drawn) = (self.chosen, cx.entity().downgrade(), theme.clone());
        let thumbs = self.thumbs.clone();
        let view = cx.entity_id();
        let height = Self::row_height(theme);
        let shown = rows(
            "conflict-rows",
            self.scroll.clone(),
            self.tops(theme),
            height,
            view,
            move |range, width, window, cx| {
                let theme = &drawn;
                range
                    .filter_map(|row_at| match laid.get(row_at)? {
                        folder @ Row::Folder { .. } => {
                            folder_row(theme, folder, row_at, width, &me)
                        }
                        Row::Texture { at, depth } => {
                            let entry = *listed.get(*at)?;
                            let side =
                                (f32::from(theme.row()) * window.scale_factor()).round() as u32;
                            let picture = in_use(&list, entry).and_then(|file| {
                                crate::ui::thumbs::thumb(&thumbs, &file, (side, side), view, cx)
                            });
                            Some(texture_row(
                                theme,
                                &list,
                                (entry, *at, *depth),
                                (*at == chosen, marks[*at]),
                                (width, height),
                                picture,
                                &me,
                            ))
                        }
                    })
                    .collect()
            },
        );
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(shown)
            .child(bar(theme, self.scroll.clone(), view))
            .into_any_element()
    }
}

pub(super) fn in_use(list: &ConflictList, entry: usize) -> Option<String> {
    let &first = list.entries[entry].item.members.first()?;
    let shown = &list.textures[first];
    let file = shown.viewable.get(shown.texture.in_use)?.as_ref()?;
    Some(file.to_string_lossy().into_owned())
}

/// As the mod's file spells it; a set without its side.
pub(super) fn file_name(
    shown: &crate::workspace::textures::conflict_list::Entry,
    texture: &rimstack_core::mods::versions::Texture,
) -> String {
    let key = shown.item.key.trim_end_matches('*');
    let lower = key.rsplit('/').next().unwrap_or(key);
    let files = texture.versions[texture.in_use].files.iter();
    let spelled = files
        .filter_map(|f| rimstack_core::mods::hidden::original_of(f).or_else(|| Some(f.clone())))
        .filter_map(|f| Some(f.file_stem()?.to_string_lossy().into_owned()))
        .map(|stem| stem.trim_end_matches(".png").to_string())
        .find(|stem| stem.to_lowercase().starts_with(lower));
    let spelled = spelled.and_then(|stem| Some(stem.get(..lower.len())?.to_string()));
    spelled.unwrap_or_else(|| lower.to_string())
}

fn texture_row(
    theme: &Theme,
    list: &ConflictList,
    (entry, at, depth): (usize, usize, usize),
    (current, mark): (bool, Option<&'static str>),
    (width, height): (Pixels, Pixels),
    picture: Option<std::sync::Arc<gpui::RenderImage>>,
    me: &WeakEntity<ConflictsView>,
) -> AnyElement {
    let c = &theme.colours;
    let shown = &list.entries[entry];
    let &first = shown.item.members.first().expect("an entry has a texture");
    let texture = &list.textures[first].texture;
    let file = file_name(shown, texture);
    let used = list
        .owner(texture.versions[texture.in_use].owner)
        .name
        .clone();
    let about = match shown.item.members.len() {
        1 => say!("{} versions, {} in use", texture.versions.len(), used),
        sides => say!(
            "{} sides, {} versions, {} in use",
            sides,
            texture.versions.len(),
            used
        ),
    };
    let thumb = theme.row();
    let left = theme::GAP_LARGE * depth as f32 + theme::GAP_LARGE;
    let me = me.clone();
    div()
        .id(("conflict", at))
        .relative()
        .w(width)
        .h(height)
        .cursor_pointer()
        .when(shown.state.is_reviewed() && !current, |d| {
            d.opacity(theme::DIMMED)
        })
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(theme::GAP_SMALL)
                .right(theme::GAP_SMALL)
                .rounded(theme::CORNER)
                .when(current, |d| d.bg(c.chosen))
                .when(!current, |d| d.hover(|d| d.bg(theme.hover_wash()))),
        )
        .child(
            div()
                .absolute()
                .left(left)
                .right(theme::GAP_WIDE + theme::GAP_HAIR)
                .top_0()
                .bottom_0()
                .flex()
                .items_center()
                .gap(theme::GAP)
                .child(
                    div()
                        .flex_none()
                        .size(thumb)
                        .rounded(theme::GAP_HAIR)
                        .bg(c.ctl)
                        .overflow_hidden()
                        .when_some(picture, |d, picture| d.child(img(picture).size_full())),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .sized_text(theme, theme.body())
                                .text_color(if current { c.on_selected } else { c.ink })
                                .child(file),
                        )
                        .child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .sized_text(theme, theme.small())
                                .text_color(if current { c.on_selected_dim } else { c.ink3 })
                                .child(put(&about)),
                        ),
                )
                .when_some(mark, |d, mark| {
                    let tone = match mark {
                        "triangle-alert" => c.warn,
                        "refresh-cw" => c.accent,
                        _ => c.ink2,
                    };
                    d.child(icon(mark, theme.icon(), tone))
                }),
        )
        .on_click(move |_, _, cx| {
            let _ = me.update(cx, |view, cx| view.look_at(at, cx));
        })
        .into_any_element()
}

fn folder_row(
    theme: &Theme,
    row: &Row,
    at: usize,
    width: Pixels,
    me: &WeakEntity<ConflictsView>,
) -> Option<AnyElement> {
    let Row::Folder {
        path,
        name,
        depth,
        textures,
        open,
    } = row
    else {
        return None;
    };
    let c = &theme.colours;
    let (me, path) = (me.clone(), path.clone());
    let chevron = if *open {
        "chevron-down"
    } else {
        "chevron-right"
    };
    Some(
        div()
            .id(("conflict-folder", at))
            .relative()
            .w(width)
            .h(theme.row())
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(theme::GAP_SMALL)
                    .right(theme::GAP_SMALL)
                    .rounded(theme::CORNER)
                    .hover(|d| d.bg(theme.hover_wash())),
            )
            .child(
                div()
                    .absolute()
                    .left(theme::GAP_LARGE * *depth as f32 + theme::GAP_SMALL)
                    .right(theme::GAP_WIDE + theme::GAP_HAIR)
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .gap(theme::GAP_TINY)
                    .child(icon(chevron, theme.icon(), c.ink2))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .sized_text(theme, theme.body())
                            .font_weight(theme.semibold)
                            .text_color(c.ink)
                            .child(name.clone()),
                    )
                    .child(label(theme, theme.small(), c.ink2, count(*textures))),
            )
            .on_click(move |_, _, cx| {
                let _ = me.update(cx, |view, cx| view.fold(&path, cx));
            })
            .into_any_element(),
    )
}
