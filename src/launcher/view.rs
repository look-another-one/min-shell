use super::Launcher;
use gpui::{Context, FontWeight, MouseButton, Window, div, img, prelude::*, px, rgb, uniform_list};

impl Launcher {
    fn row(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_calc = ix == 0 && self.calc.is_some();
        let (title, icon) = match &self.calc {
            Some(result) if is_calc => (result.clone(), None),
            _ => {
                let app = &self.apps[self.hits[ix - self.calc.is_some() as usize]];
                (app.name.clone(), app.icon.clone())
            }
        };
        let on = ix == self.selected;
        div().h(px(51.)).pb(px(3.)).child(
            div()
                .id(ix)
                .h(px(48.))
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(9.))
                .border_1()
                .border_color(if on { rgb(0x536a52) } else { rgb(0x191d20) })
                .when(on, |d| d.bg(rgb(0x29382c)))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| this.run(ix, window, cx)),
                )
                .child(
                    div()
                        .size(px(34.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        // only the calculator's "=" gets a tile; app icons stand on their own
                        .when(is_calc, |d| {
                            d.bg(if on { rgb(0x354638) } else { rgb(0x252c30) })
                                .text_color(rgb(0xa7d98c))
                                .child("=")
                        })
                        .children(icon.map(|p| img(p).size(px(32.)))),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(if on { rgb(0xf2f5f3) } else { rgb(0xdde4e3) })
                            .child(title),
                    ),
                ),
        )
    }
}

impl Render for Launcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.query.is_empty();
        let count = self.hits.len();
        let rows = self.rows();

        let search = div()
            .h(px(68.))
            .px(px(16.))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(rgb(0x353f43))
            .child(
                div()
                    .flex_1()
                    .h(px(38.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .border_1()
                    .border_color(rgb(0x353f43))
                    .bg(rgb(0x15191b))
                    .text_size(px(13.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(if empty { rgb(0xa6b2b5) } else { rgb(0xf2f5f3) })
                            .child(if empty {
                                "Search applications…".to_string()
                            } else {
                                format!("{}▏", self.query)
                            }),
                    ),
            );

        let heading = div()
            .px(px(4.))
            .flex()
            .justify_between()
            .text_color(rgb(0x8e9da2))
            .line_height(px(16.))
            .child(
                div()
                    .text_size(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .child("APPLICATIONS"),
            )
            .child(div().text_size(px(11.)).child(format!("{count} apps")));

        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .font_family("JetBrainsMono Nerd Font")
            .bg(rgb(0x191d20))
            .border_1()
            .border_color(rgb(0x3a4448))
            .child(search)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(14.))
                    .child(heading)
                    .child(
                        uniform_list(
                            "apps",
                            rows,
                            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                                range.map(|ix| this.row(ix, cx)).collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .flex_1(),
                    ),
            )
    }
}
