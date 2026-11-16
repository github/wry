// Copyright 2020-2024 Tauri Programme within The Commons Conservancy
// SPDX-License-Identifier: Apache-2.0
// SPDX-License-Identifier: MIT

#[cfg(target_os = "macos")]
use objc2::DefinedClass;
use objc2::{MainThreadOnly, define_class, msg_send, rc::Retained};
#[cfg(target_os = "macos")]
use objc2_app_kit::{
  NSApplication, NSEvent, NSView, NSViewFrameDidChangeNotification, NSWindow, NSWindowButton,
  NSWindowStyleMask,
};
use objc2_foundation::MainThreadMarker;
#[cfg(target_os = "macos")]
use objc2_foundation::{
  NSNotification, NSNotificationCenter, NSObject, NSObjectNSDelayedPerforming, NSRect,
};
#[cfg(target_os = "ios")]
use objc2_ui_kit::UIView as NSView;

pub struct WryWebViewParentIvars {
  #[cfg(target_os = "macos")]
  traffic_light_inset: std::cell::Cell<Option<dpi::Position>>,
  #[cfg(target_os = "macos")]
  restoring_traffic_lights: std::cell::Cell<bool>,
  #[cfg(target_os = "macos")]
  traffic_light_restore_pending: std::cell::Cell<bool>,
}

define_class!(
  #[unsafe(super(NSView))]
  #[ivars = WryWebViewParentIvars]
  pub struct WryWebViewParent;

  /// Overridden NSView methods.
  impl WryWebViewParent {
    #[cfg(target_os = "macos")]
    #[unsafe(method(keyDown:))]
    fn key_down(&self, event: &NSEvent) {
      let mtm = MainThreadMarker::new().unwrap();
      let app = NSApplication::sharedApplication(mtm);
      unsafe {
        if let Some(menu) = app.mainMenu() {
          menu.performKeyEquivalent(event);
        }
      }
    }

    #[cfg(target_os = "macos")]
    #[unsafe(method(drawRect:))]
    fn draw(&self, _dirty_rect: NSRect) {
      self.restore_traffic_lights();
    }

    #[cfg(target_os = "macos")]
    #[unsafe(method(viewDidMoveToWindow))]
    fn view_did_move_to_window(&self) {
      unsafe {
        let _: () = msg_send![super(self), viewDidMoveToWindow];
      }
      self.observe_traffic_lights();
    }

    #[cfg(target_os = "macos")]
    #[unsafe(method(trafficLightFrameChanged:))]
    fn traffic_light_frame_changed(&self, _notification: &NSNotification) {
      self.schedule_traffic_light_restore();
    }

    #[cfg(target_os = "macos")]
    #[unsafe(method(restoreTrafficLights:))]
    fn restore_traffic_lights_callback(&self, _object: Option<&NSObject>) {
      self.ivars().traffic_light_restore_pending.set(false);
      self.restore_traffic_lights();
    }
  }
);

impl WryWebViewParent {
  #[allow(dead_code)]
  pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
    let delegate = WryWebViewParent::alloc(mtm).set_ivars(WryWebViewParentIvars {
      #[cfg(target_os = "macos")]
      traffic_light_inset: Default::default(),
      #[cfg(target_os = "macos")]
      restoring_traffic_lights: Default::default(),
      #[cfg(target_os = "macos")]
      traffic_light_restore_pending: Default::default(),
    });
    unsafe { msg_send![super(delegate), init] }
  }

  #[cfg(target_os = "macos")]
  pub fn set_traffic_light_inset(&self, position: dpi::Position) {
    self.ivars().traffic_light_inset.set(Some(position));

    self.observe_traffic_lights();
    self.restore_traffic_lights();
  }

  #[cfg(target_os = "macos")]
  fn restore_traffic_lights(&self) {
    if self.ivars().restoring_traffic_lights.replace(true) {
      return;
    }
    if let (Some(position), Some(window)) = (self.ivars().traffic_light_inset.get(), self.window())
    {
      if window.contentView().as_deref() == Some(self as &NSView) {
        let position = position.to_logical(window.backingScaleFactor());
        unsafe { inset_traffic_lights(&window, position.x, position.y) };
      }
    }
    self.ivars().restoring_traffic_lights.set(false);
  }

  #[cfg(target_os = "macos")]
  fn observe_traffic_lights(&self) {
    unsafe {
      let center = NSNotificationCenter::defaultCenter();
      center.removeObserver_name_object(self, Some(NSViewFrameDidChangeNotification), None);
      NSObject::cancelPreviousPerformRequestsWithTarget_selector_object(
        self,
        objc2::sel!(restoreTrafficLights:),
        None,
      );
      self.ivars().traffic_light_restore_pending.set(false);
      if self.ivars().traffic_light_inset.get().is_none() {
        return;
      }
      let Some(window) = self.window() else { return };
      let Some(close) = window.standardWindowButton(NSWindowButton::CloseButton) else {
        return;
      };
      let Some(container) = close.superview().and_then(|view| view.superview()) else {
        return;
      };
      let miniaturize = window.standardWindowButton(NSWindowButton::MiniaturizeButton);
      let zoom = window.standardWindowButton(NSWindowButton::ZoomButton);
      for view in [
        Some(&*container),
        Some(&*close as &NSView),
        miniaturize.as_deref().map(|button| button as &NSView),
        zoom.as_deref().map(|button| button as &NSView),
      ]
      .into_iter()
      .flatten()
      {
        view.setPostsFrameChangedNotifications(true);
        center.addObserver_selector_name_object(
          self,
          objc2::sel!(trafficLightFrameChanged:),
          Some(NSViewFrameDidChangeNotification),
          Some(view),
        );
      }

      self.schedule_traffic_light_restore();
    }
  }

  #[cfg(target_os = "macos")]
  pub fn clear_traffic_light_inset(&self) {
    self.ivars().traffic_light_inset.set(None);
    self.observe_traffic_lights();
  }

  #[cfg(target_os = "macos")]
  fn schedule_traffic_light_restore(&self) {
    if self.ivars().restoring_traffic_lights.get()
      || self.ivars().traffic_light_restore_pending.replace(true)
    {
      return;
    }
    // AppKit may reset several frames in one layout pass. Repair after it finishes,
    // without requiring a redraw or repeatedly scheduling our own frame changes.
    unsafe {
      self.performSelector_withObject_afterDelay(objc2::sel!(restoreTrafficLights:), None, 0.0);
    }
  }
}

#[cfg(target_os = "macos")]
impl Drop for WryWebViewParent {
  fn drop(&mut self) {
    unsafe {
      NSNotificationCenter::defaultCenter().removeObserver(self);
      NSObject::cancelPreviousPerformRequestsWithTarget_selector_object(
        self,
        objc2::sel!(restoreTrafficLights:),
        None,
      );
    }
  }
}

#[cfg(target_os = "macos")]
pub unsafe fn inset_traffic_lights(window: &NSWindow, x: f64, y: f64) {
  unsafe {
    if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
      return;
    }
    let Some(close) = window.standardWindowButton(NSWindowButton::CloseButton) else {
      #[cfg(feature = "tracing")]
      tracing::warn!("skipping inset_traffic_lights, close button not found");
      return;
    };
    let Some(miniaturize) = window.standardWindowButton(NSWindowButton::MiniaturizeButton) else {
      #[cfg(feature = "tracing")]
      tracing::warn!("skipping inset_traffic_lights, miniaturize button not found");
      return;
    };
    let zoom = window.standardWindowButton(NSWindowButton::ZoomButton);

    let Some(buttons_view) = close.superview() else {
      return;
    };
    if miniaturize.superview().as_deref() != Some(&*buttons_view) {
      return;
    }
    let Some(title_bar_container_view) = buttons_view.superview() else {
      return;
    };
    // Fullscreen and native overlays can temporarily move the controls elsewhere.
    let Some(window_frame_view) = window.contentView().and_then(|view| view.superview()) else {
      return;
    };
    if title_bar_container_view.superview().as_deref() != Some(&*window_frame_view) {
      return;
    }

    let close_rect = NSView::frame(&close);
    let title_bar_frame_height = close_rect.size.height + y;
    let mut title_bar_rect = NSView::frame(&title_bar_container_view);
    title_bar_rect.size.height = title_bar_frame_height;
    title_bar_rect.origin.y = window.frame().size.height - title_bar_frame_height;
    if title_bar_container_view.frame() != title_bar_rect {
      title_bar_container_view.setFrame(title_bar_rect);
    }

    let space_between = NSView::frame(&miniaturize).origin.x - close_rect.origin.x;

    let mut window_buttons = vec![close, miniaturize];
    if let Some(zoom) = zoom {
      window_buttons.push(zoom);
    }

    for (i, button) in window_buttons.into_iter().enumerate() {
      let mut rect = NSView::frame(&button);
      rect.origin.x = x + (i as f64 * space_between);
      if button.superview().as_deref() == Some(&*buttons_view)
        && NSView::frame(&button).origin != rect.origin
      {
        button.setFrameOrigin(rect.origin);
      }
    }
  }
}
