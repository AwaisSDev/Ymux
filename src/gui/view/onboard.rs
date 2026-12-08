//! The onboarding screens (src/gui/onboard.rs): your name, then the walkthrough video. They
//! cover the whole window, in the app's own theme.

use rune::{Color, Cursor, Cx, El, Icon, SurfaceFit, col, el, icon, row, text, text_input};

use crate::gui::Gui;
use crate::gui::icons;
use crate::gui::onboard::{self, Onboard, PLAYS_VIDEO, Step};
use crate::gui::theme::{Ui, ui_font};
use crate::gui::view::ib;
use crate::gui::view::sidebar::logo;

const HEAD_H: f32 = 56.0;
/// The video's shape (1440 × 900).
const ASPECT: f32 = 1.6;

fn title_font(size: f32) -> rune::TextStyle {
  rune::TextStyle { tracking: -size * 0.02, ..ui_font(size, 650.0) }
}

/// A squircle button: filled (Continue) or outlined.
fn button(ui: &Ui, label: &str, ic: Option<&'static Icon>, filled: bool) -> El {
  let (bg, fg) = if filled { (ui.text, ui.bg) } else { (Color::TRANSPARENT, ui.text) };
  let mut b = row().h(36.0).px(16.0).gap(7.0).radius(9.0).continuous_corners().items_center().cursor(Cursor::Pointer).fill(bg);
  b = if filled { b.hover_brightness(0.92) } else { b.border(1.0, ui.line2).hover(ui.hover) };
  b = b.child(text(label.to_string()).font(ui_font(14.0, 500.0)).color(fg).nowrap());
  if let Some(ic) = ic {
    b = b.child(icon(ic, 15.0).color(fg));
  }
  b
}

/// A text-only button (Skip).
fn quiet(ui: &Ui, label: &str) -> El {
  row().h(32.0).px(10.0).radius(8.0).continuous_corners().items_center().cursor(Cursor::Pointer).hover(ui.hover).child(text(label.to_string()).font(ui_font(13.5, 500.0)).color(ui.text2).nowrap())
}

fn head(ui: &Ui, o: &Onboard) -> El {
  let mut right = row().gap(6.0).items_center();
  if !o.again {
    let n = if o.step == Step::Name { 1 } else { 2 };
    right = right.child(text(format!("Step {n} of 2")).font(ui_font(13.0, 400.0)).color(ui.text3).nowrap().mr(6.0));
  }
  right = match o.step {
    Step::Name => right,
    Step::Video => right.child(quiet(ui, if o.again { "Close" } else { "Skip" }).help("Esc").on_press(|s: &mut Gui| s.onboard_done())),
  };
  row()
    .h(HEAD_H)
    .px(22.0)
    .items_center()
    .justify_between()
    .child(
      row()
        .gap(9.0)
        .items_center()
        .child(icon(logo(ui.dark), 22.0))
        .child(text("YMUX").font(rune::TextStyle { tracking: 13.0 * 0.08, ..ui_font(13.0, 650.0) }).color(ui.text).nowrap()),
    )
    .child(right)
}

fn name_step(ui: &Ui, o: &Onboard, ww: f32) -> El {
  let field = text_input(&o.name, ui_font(15.0, 400.0))
    .key("onboard-name")
    .single_line()
    .autofocus()
    .grow(1.0)
    .color(ui.text)
    .placeholder("Your name", ui.text3)
    .on_edit(|s: &mut Gui| &mut s.onboard.as_mut().expect("onboarding open").name);
  let field = row().h(46.0).px(14.0).items_center().radius(10.0).continuous_corners().fill(ui.field).border(1.0, ui.line).child(field);
  col().grow(1.0).items_center().justify_center().pb(HEAD_H).child(
    col()
      .w(420.0_f32.min(ww - 48.0))
      .child(icon(logo(ui.dark), 44.0))
      .child(text("Welcome to YMUX").font(ui_font(14.0, 500.0)).color(ui.text2).mt(22.0))
      .child(text("What should we call you?").font(title_font(30.0)).color(ui.text).mt(6.0).wrap())
      .child(text("YMUX says hello with it. It stays on this computer and is never uploaded.").font(ui_font(14.5, 400.0)).color(ui.text2).mt(8.0).wrap())
      .child(field.mt(24.0))
      .child(
        row()
          .gap(8.0)
          .mt(16.0)
          .child(button(ui, "Continue", Some(&icons::ARROW_RIGHT), true).help("Enter").on_press(|s: &mut Gui| s.onboard_next()))
          .child(button(ui, "Skip", None, false).help("Esc").on_press(|s: &mut Gui| s.onboard_skip_name())),
      ),
  )
}

/// The thin bar under the video, filled to the time played.
fn bar(ui: &Ui, frac: f32, width: f32) -> El {
  let fill = (width * frac.clamp(0.0, 1.0)).max(0.0);
  el().key("onboard-bar").grow(1.0).min_w(40.0).h(4.0).radius(2.0).fill(ui.line2).child(el().w(fill).h(4.0).radius(2.0).fill(ui.text))
}

fn video_step(s: &Gui, ui: &Ui, o: &Onboard, ww: f32, wh: f32, cx: &mut Cx<Gui>) -> El {
  // The video as large as fits under the title and above the controls.
  let vw = (ww - 64.0).min((wh - HEAD_H - 64.0 - 76.0 - 24.0) * ASPECT).max(240.0);
  let vh = vw / ASPECT;
  let title = if o.again {
    "The walkthrough".to_string()
  } else if s.name.is_empty() {
    "Here's how YMUX works.".to_string()
  } else {
    format!("Here's how it works, {}.", s.name)
  };
  let note = if PLAYS_VIDEO { "Thirty seconds in the real window. Space pauses." } else { "Thirty seconds in the real window." };
  let top = row()
    .w(vw)
    .h(64.0)
    .items_center()
    .justify_between()
    .gap(16.0)
    .child(text(title).font(title_font(24.0)).color(ui.text).nowrap().truncate().shrink())
    .child(text(note).font(ui_font(13.5, 400.0)).color(ui.text3).nowrap());
  let mut frame = col().key("onboard-video").w(vw).h(vh).radius(12.0).continuous_corners().clip_rounded(12.0).fill(rune::Color::BLACK).border(1.0, ui.line).items_center().justify_center();
  let failed = o.failed();
  frame = match (&o.player, &o.still, &o.error) {
    (_, _, Some(e)) => frame.child(text(e.clone()).font(ui_font(14.0, 400.0)).color(Color::WHITE).wrap().max_w(vw * 0.7)),
    (Some(p), _, _) if failed.is_none() => frame.video(p, SurfaceFit::Fit),
    (_, Some(img), _) => frame.pixels_fit(img.pixels(), SurfaceFit::Fit),
    _ => frame,
  };
  let mut controls = row().w(vw).h(76.0).gap(8.0).items_center();
  if let Some(why) = &failed {
    controls = controls.child(text(format!("The video could not play here ({why}).")).font(ui_font(12.5, 400.0)).color(ui.text3).nowrap().truncate().grow(1.0).min_w(0.0));
  } else if o.player.is_some() {
    let (ic, help) = if o.playing() { (&icons::PAUSE, "Pause  Space") } else { (&icons::PLAY, "Play  Space") };
    let width = cx.layout_size("onboard-bar").map(|[w, _]| w).unwrap_or(vw * 0.5);
    let (frac, time) = match o.progress() {
      Some((t, d)) => ((t / d) as f32, format!("{} / {}", onboard::clock(t), onboard::clock(d))),
      None => (0.0, String::new()),
    };
    controls = controls
      .child(ib(ui, ic, 32.0).help(help).on_press(|s: &mut Gui| s.onboard_toggle()))
      .child(ib(ui, &icons::ROTATE_CCW, 32.0).help("Watch again").on_press(|s: &mut Gui| s.onboard_restart()))
      .child(bar(ui, frac, width).mx(8.0))
      .child(text(time).font(ui_font(12.5, 400.0)).color(ui.text3).nowrap().min_w(76.0));
  } else if o.still.is_some() {
    controls = controls
      .child(button(ui, "Play video", Some(&icons::PLAY), false).help("Opens in your video player").on_press(|s: &mut Gui| s.open_video_elsewhere()))
      .child(text("The window can't play video on Linux yet.").font(ui_font(12.5, 400.0)).color(ui.text3).nowrap().truncate().grow(1.0).min_w(0.0).ml(6.0));
  }
  if o.player.is_none() && o.still.is_none() {
    controls = controls.child(el().grow(1.0));
  }
  controls = controls.child(button(ui, if o.again { "Done" } else { "Continue" }, Some(&icons::ARROW_RIGHT), true).ml(8.0).help("Enter").on_press(|s: &mut Gui| s.onboard_done()));
  col().grow(1.0).items_center().child(top).child(frame).child(controls)
}

pub fn view(s: &Gui, ui: &Ui, cx: &mut Cx<Gui>) -> El {
  let Some(o) = &s.onboard else { return el() };
  let (ww, wh) = cx.window_size();
  let body = match o.step {
    Step::Name => name_step(ui, o, ww),
    Step::Video => video_step(s, ui, o, ww, wh, cx),
  };
  col()
    .key("onboard")
    .w(ww)
    .h(wh)
    .fill(ui.bg)
    .color(ui.text)
    .raise()
    .absolute(0.0, 0.0)
    .child(head(ui, o))
    .child(body)
    .modal(false, |_: &mut Gui| {})
}
