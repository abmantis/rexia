//! A light border keeps its weight around a rounded corner, drawn by the patched renderer.
use gpui::{
    AppContext, Context, HeadlessAppContext, IntoElement, ParentElement, Render, Styled, Window,
    div, px, rgb, size,
};
use std::sync::Arc;

const BACKGROUND: u32 = 0x070c12;
const LINE: u32 = 0x8c9ec1;

/// A box with a border one device pixel wide at the headless scale of 2.
struct Bordered;

impl Render for Bordered {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(BACKGROUND)).p(px(4.)).child(
            div()
                .size(px(40.))
                .rounded(px(16.))
                .border(px(0.5))
                .border_color(rgb(LINE)),
        )
    }
}

/// The light a green channel value gives off.
fn light(value: u8) -> f32 {
    (f32::from(value) / 255.).powf(2.2)
}

#[test]
fn corners_look_as_heavy_as_straight_lines() {
    // Drawing needs a GPU, which build sandboxes such as Nix's don't have.
    if let Err(error) = gpui_platform::current_headless_renderer() {
        eprintln!("skipped: {error:#}");
        return;
    }
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_wgpu::CosmicTextSystem::new("DM Sans")),
        Arc::new(rexia::ui::icons::Assets),
        gpui_platform::current_headless_renderer,
    );
    let window = app
        .open_window(size(px(48.), px(48.)), |_, cx| cx.new(|_| Bordered))
        .unwrap();
    let image = app.capture_screenshot(window.into()).unwrap();
    if let Ok(path) = std::env::var("REXIA_SHOT_DIR") {
        image
            .save(std::path::Path::new(&path).join("border-corners.png"))
            .unwrap();
    }
    assert_eq!(image.width(), 96, "a scale of 2");

    let dark = light((BACKGROUND >> 8) as u8);
    // The light a row's crossing of the left edge adds to the background.
    let crossing = |y: u32| -> f32 {
        (0..48)
            .map(|x| light(image.get_pixel(x, y).0[1]) - dark)
            .sum()
    };
    let straight = crossing(48);
    // Around the corner's middle, where a row crosses the line at about 45 degrees.
    let slant = (15..21).map(crossing).sum::<f32>() / 6.;
    let weight = slant / straight / std::f32::consts::SQRT_2;
    println!("the corner has {weight:.2} of the straight line's weight");
    assert!((0.82..1.05).contains(&weight), "{weight}");
}
