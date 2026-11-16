// Copyright 2026 Tauri Programme within The Commons Conservancy
// SPDX-License-Identifier: Apache-2.0
// SPDX-License-Identifier: MIT

// Run with `cargo test --test macos_traffic_lights`.
// Add `-- --fullscreen` to also exercise a native fullscreen transition.
// AppKit must run on the process main thread, not a libtest worker.
#[cfg(all(target_os = "macos", not(miri)))]
fn main() {
  native::run();
}

#[cfg(all(target_os = "macos", not(miri)))]
mod native {
  use std::{
    cell::Cell,
    time::{Duration, Instant},
  };

  use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
  };
  use objc2_app_kit::{
    NSView, NSViewFrameDidChangeNotification, NSWindow, NSWindowButton, NSWindowStyleMask,
  };
  use objc2_foundation::{
    NSDate, NSNotification, NSNotificationCenter, NSObject, NSRect, NSRunLoop, NSString,
  };
  use tao::{
    event::{Event, StartCause},
    event_loop::{ControlFlow, EventLoop},
    platform::{
      macos::{WindowBuilderExtMacOS, WindowExtMacOS},
      run_return::EventLoopExtRunReturn,
    },
    window::{Fullscreen, WindowBuilder},
  };
  use wry::{
    WebViewBuilder, WebViewBuilderExtDarwin, WebViewExtMacOS,
    dpi::{LogicalPosition, PhysicalPosition},
  };

  define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<usize>]
    struct FrameCounter;

    impl FrameCounter {
      #[unsafe(method(frameChanged:))]
      fn frame_changed(&self, _notification: &NSNotification) {
        self.ivars().set(self.ivars().get() + 1);
      }
    }
  );

  fn pump() {
    NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
  }

  fn wait_for(description: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
      assert!(Instant::now() < deadline, "timed out: {description}");
      pump();
    }
  }

  fn frames(window: &NSWindow) -> [NSRect; 4] {
    unsafe {
      let buttons = [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
      ]
      .map(|kind| window.standardWindowButton(kind).unwrap());
      [
        NSView::frame(&buttons[0]),
        NSView::frame(&buttons[1]),
        NSView::frame(&buttons[2]),
        buttons[0].superview().unwrap().superview().unwrap().frame(),
      ]
    }
  }

  fn has_inset(window: &NSWindow, x: f64, y: f64) -> bool {
    let [close, miniaturize, zoom, container] = frames(window);
    let spacing = miniaturize.origin.x - close.origin.x;
    close.origin.x == x
      && spacing > 0.0
      && zoom.origin.x == x + spacing * 2.0
      && container.size.height == close.size.height + y
      && container.origin.y == window.frame().size.height - container.size.height
  }

  // Deliberately disable automatic deferred display to exercise draw-independent recovery.
  #[allow(deprecated)]
  pub fn run() {
    let mtm = MainThreadMarker::new().expect("AppKit requires the main thread");
    let mut event_loop = EventLoop::new();
    let window = WindowBuilder::new()
      .with_title("Traffic light regression")
      .with_titlebar_transparent(true)
      .with_title_hidden(true)
      .with_fullsize_content_view(true)
      .build(&event_loop)
      .unwrap();
    let ns_window = unsafe { &*window.ns_window().cast::<NSWindow>() };
    ns_window.setAutodisplay(false);
    let webview = WebViewBuilder::new()
      .with_html("<html><body>Traffic light regression</body></html>")
      .with_traffic_light_inset(LogicalPosition::new(16.0, 22.0))
      .build(&window)
      .unwrap();
    wait_for("initial content-view attachment", || {
      has_inset(ns_window, 16.0, 22.0)
    });

    // Neither a native title change nor the run loop requests a content redraw.
    ns_window.setTitle(&NSString::from_str("A native title change"));
    wait_for("title change without redraw", || {
      has_inset(ns_window, 16.0, 22.0)
    });

    // Change the desired inset while a repair of the old one is queued.
    ns_window.setTitle(&NSString::from_str("Queue repair"));
    webview
      .set_traffic_light_inset(LogicalPosition::new(30.0, 34.0))
      .unwrap();
    ns_window.setTitle(&NSString::from_str("Runtime inset"));
    wait_for("latest runtime inset", || has_inset(ns_window, 30.0, 34.0));

    let parent = ns_window.contentView().unwrap();
    for i in 0..10 {
      ns_window.setTitle(&NSString::from_str(&format!("Repeated native layout {i}")));
      parent.setNeedsLayout(true);
      parent.layoutSubtreeIfNeeded();
    }
    wait_for("coalesced layout", || has_inset(ns_window, 30.0, 34.0));
    for _ in 0..5 {
      parent.setNeedsDisplay(true);
      parent.displayIfNeeded();
      pump();
      assert!(has_inset(ns_window, 30.0, 34.0));
    }

    let mut rect = ns_window.frame();
    rect.size.width += 100.0;
    rect.size.height += 80.0;
    ns_window.setFrame_display(rect, false);
    wait_for("resize", || has_inset(ns_window, 30.0, 34.0));

    // Detaching stops recovery; reattaching installs it for the current window.
    let replacement = NSView::new(mtm);
    ns_window.setTitle(&NSString::from_str(
      "Queue repair before content replacement",
    ));
    ns_window.setContentView(Some(&replacement));
    ns_window.setTitle(&NSString::from_str("Detached content"));
    let detached_frames = frames(ns_window);
    let scale = ns_window.backingScaleFactor();
    webview
      .set_traffic_light_inset(PhysicalPosition::new(24.0 * scale, 26.0 * scale))
      .unwrap();
    for _ in 0..5 {
      pump();
    }
    assert_eq!(frames(ns_window), detached_frames);
    ns_window.setContentView(Some(&parent));
    wait_for("content-view reattachment", || {
      has_inset(ns_window, 24.0, 26.0)
    });
    webview
      .set_traffic_light_inset(LogicalPosition::new(30.0, 34.0))
      .unwrap();

    unsafe {
      let close = ns_window
        .standardWindowButton(NSWindowButton::CloseButton)
        .unwrap();
      close.setHidden(true);
      ns_window.setTitle(&NSString::from_str("Hidden controls"));
      wait_for("hidden controls retain their inset", || {
        has_inset(ns_window, 30.0, 34.0)
      });
      assert!(close.isHidden());
      close.setHidden(false);
      ns_window.setTitle(&NSString::from_str("Visible controls"));
      wait_for("visible controls", || has_inset(ns_window, 30.0, 34.0));

      let buttons_view = close.superview().unwrap();
      close.removeFromSuperview();
      replacement.addSubview(&close);
      let detached_close = NSView::frame(&close);
      parent.setNeedsDisplay(true);
      parent.displayIfNeeded();
      for _ in 0..5 {
        pump();
      }
      assert_eq!(NSView::frame(&close), detached_close);
      close.removeFromSuperview();
      buttons_view.addSubview(&close);
      ns_window.setTitle(&NSString::from_str("Reattached controls"));
      wait_for("reattached controls", || has_inset(ns_window, 30.0, 34.0));
    }

    let other_window = WindowBuilder::new()
      .with_title("No custom inset")
      .with_titlebar_transparent(true)
      .with_fullsize_content_view(true)
      .build(&event_loop)
      .unwrap();
    let other_native = unsafe { &*other_window.ns_window().cast::<NSWindow>() };
    other_native.setAutodisplay(false);
    let other_webview = WebViewBuilder::new().build(&other_window).unwrap();
    other_native.setTitle(&NSString::from_str("Native layout without an inset"));
    let other_frames = frames(other_native);
    for _ in 0..5 {
      pump();
    }
    assert_eq!(frames(other_native), other_frames);
    assert!(
      has_inset(ns_window, 30.0, 34.0),
      "observers must be window-scoped"
    );
    drop(other_webview);
    drop(other_window);

    if std::env::args().any(|arg| arg == "--fullscreen") {
      ns_window.setAutodisplay(true);
      let deadline = Instant::now() + Duration::from_secs(15);
      let mut entered = None;
      let mut leaving = false;
      let mut recovered = false;
      event_loop.run_return(|event, _, control_flow| {
        *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(10));
        if matches!(event, Event::NewEvents(StartCause::Init)) {
          window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let fullscreen = ns_window
          .styleMask()
          .contains(NSWindowStyleMask::FullScreen);
        if fullscreen && entered.is_none() {
          entered = Some(Instant::now());
        }
        if !leaving && entered.is_some_and(|time| time.elapsed() > Duration::from_secs(2)) {
          leaving = true;
          window.set_fullscreen(None);
        }
        if leaving && !fullscreen && has_inset(ns_window, 30.0, 34.0) {
          recovered = true;
          *control_flow = ControlFlow::Exit;
        }
        if Instant::now() > deadline {
          window.set_fullscreen(None);
          *control_flow = ControlFlow::Exit;
        }
      });
      assert!(
        recovered,
        "native fullscreen transition did not recover the inset"
      );
      ns_window.setAutodisplay(false);
    }

    // Observe only our native titlebar, not unrelated WebKit rendering.
    let counter = FrameCounter::alloc(mtm).set_ivars(Cell::new(0));
    let counter: Retained<FrameCounter> = unsafe { msg_send![super(counter), init] };
    let center = NSNotificationCenter::defaultCenter();
    unsafe {
      let close = ns_window
        .standardWindowButton(NSWindowButton::CloseButton)
        .unwrap();
      center.addObserver_selector_name_object(
        &counter,
        objc2::sel!(frameChanged:),
        Some(NSViewFrameDidChangeNotification),
        Some(&close.superview().unwrap().superview().unwrap()),
      );
    };
    let stable = frames(ns_window);
    for _ in 0..10 {
      pump();
    }
    assert_eq!(frames(ns_window), stable);
    assert_eq!(counter.ivars().get(), 0, "recovery must become idle");
    unsafe { center.removeObserver(&counter) };

    ns_window.setTitle(&NSString::from_str("Queue repair before teardown"));
    drop(webview);
    let after_drop = frames(ns_window);
    for _ in 0..5 {
      pump();
    }
    assert_eq!(
      frames(ns_window),
      after_drop,
      "teardown must cancel pending repairs"
    );
    ns_window.setTitle(&NSString::from_str("After teardown"));
    let after_title = frames(ns_window);
    for _ in 0..5 {
      pump();
    }
    assert_eq!(
      frames(ns_window),
      after_title,
      "teardown must remove observers"
    );
    drop(parent);
    drop(window);
    for _ in 0..5 {
      pump();
    }
    eprintln!("macOS traffic-light native regression passed");
  }
}

#[cfg(not(all(target_os = "macos", not(miri))))]
fn main() {}
