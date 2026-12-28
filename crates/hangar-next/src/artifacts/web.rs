//! The artifact's page inside the viewer. On Windows it is a WebView2 in a borderless popup
//! window that Hangar's window owns, laid over the viewer body's rectangle: the view marks each
//! frame whether it drew that place and whether a layer (a menu, Ctrl+K, a dialog) covers it,
//! and the place's canvas reports where it was drawn. It is not a child of Hangar's window:
//! iced presents through a Direct3D flip-model swap chain, which paints over child windows on
//! every frame, so a child webview flickered while Hangar redrew. An owned popup stays above
//! its owner and draws over iced's surface, so the
//! webview hides whenever anything else should be on top. Elsewhere the page opens only in
//! `hangar-view`, since wry needs GTK's loop on Linux.
//!
//! The webview is built with `hangar_view::builder`, the same settings the `hangar-view` window
//! uses, with the same profile folder (`profile_folder`), so both share the claude.ai sign-in.
//! It is not `Send`: it lives in the window's state and is touched only on the main thread,
//! where iced runs `update`, `view` and `draw`.

use iced::widget::canvas;
use iced::{Rectangle, mouse};
use std::cell::Cell;

use super::Page;

/// Whether this build shows the page inside the window.
pub const INSIDE: bool = cfg!(windows);

/// What the view and the webview last agreed on.
#[derive(Default)]
pub struct Web {
    /// This frame's view drew the page's place.
    drawn: Cell<bool>,
    /// A layer is drawn over the window this frame.
    covered: Cell<bool>,
    /// The webview's rectangle, as last placed.
    bounds: Cell<Option<Rectangle>>,
    /// Whether the webview was last told to show.
    shown: Cell<bool>,
    /// The window's zoom this frame, which the place's bounds are measured under.
    zoom: Cell<f32>,
    /// Every show or hide decision, in order, for tests that look for flicker.
    #[cfg(test)]
    pub decisions: std::cell::RefCell<Vec<bool>>,
    #[cfg(windows)]
    host: Option<host::Host>,
}

/// Whether the page shows: the view drew its place, nothing covers it and it has room.
pub fn visible(drawn: bool, covered: bool, bounds: Option<Rectangle>) -> bool {
    drawn && !covered && bounds.is_some()
}

/// The webview's rectangle for the place drawn at `bounds`: whole logical pixels, so layout's
/// sub-pixel jitter does not move a native window, and none when there is no room for a page.
pub fn placement(bounds: Rectangle) -> Option<Rectangle> {
    let (x, y) = (bounds.x.round(), bounds.y.round());
    let (width, height) = (bounds.width.round(), bounds.height.round());
    (width >= 1.0 && height >= 1.0).then_some(Rectangle { x, y, width, height })
}

impl Web {
    /// The view starts drawing the window, zoomed by `zoom`.
    pub fn begin_frame(&self, zoom: f32) {
        self.drawn.set(false);
        self.zoom.set(zoom);
    }

    /// The viewer's body drew the page's place.
    pub fn mark_drawn(&self) {
        self.drawn.set(true);
    }

    /// The view finished: `covered` when a layer is over the window. A cover hides the page
    /// at once; anything else waits for [`Web::settle`], because a page in a tab is laid out,
    /// and so marked drawn, only after the view, inside the pane's `responsive`.
    pub fn end_frame(&self, covered: bool) {
        self.covered.set(covered);
        if covered {
            self.apply();
        }
    }

    /// The frame was drawn, the page's place included when it is on screen.
    pub fn settle(&self) {
        self.apply();
    }

    /// This frame's marks: whether the view drew the page's place, and whether it is covered.
    #[cfg(all(test, windows))]
    pub fn frame(&self) -> (bool, bool) {
        (self.drawn.get(), self.covered.get())
    }

    /// Where the page's place was last drawn, rounded to whole pixels.
    #[cfg(all(test, windows))]
    pub fn placed(&self) -> Option<Rectangle> {
        self.bounds.get()
    }

    /// Whether the page should be on screen now.
    pub fn wanted(&self) -> bool {
        visible(self.drawn.get(), self.covered.get(), self.bounds.get())
    }

    /// The place was drawn at `bounds`.
    fn place(&self, bounds: Rectangle) {
        self.drawn.set(true);
        let zoom = match self.zoom.get() {
            z if z > 0.0 => z,
            _ => 1.0,
        };
        let placed = placement(Rectangle {
            x: bounds.x * zoom,
            y: bounds.y * zoom,
            width: bounds.width * zoom,
            height: bounds.height * zoom,
        });
        if placed != self.bounds.get() {
            self.bounds.set(placed);
            #[cfg(windows)]
            if let (Some(host), Some(rect)) = (&self.host, placed) {
                host.set_bounds(rect);
            }
        }
        self.apply();
    }

    /// Hangar's window moved: the page's window moves along to the same place in it.
    pub fn follow_window(&self) {
        #[cfg(windows)]
        if let (Some(host), Some(rect)) = (&self.host, self.bounds.get()) {
            host.set_bounds(rect);
        }
    }

    /// Shows or hides the webview to match [`Web::wanted`].
    fn apply(&self) {
        #[cfg(test)]
        {
            let mut decisions = self.decisions.borrow_mut();
            if decisions.last() != Some(&self.wanted()) {
                decisions.push(self.wanted());
            }
        }
        let want = self.wanted() && self.built();
        if want == self.shown.get() {
            return;
        }
        self.shown.set(want);
        #[cfg(windows)]
        if let Some(host) = &self.host {
            if want && let Some(rect) = self.bounds.get() {
                host.set_bounds(rect);
            }
            host.set_visible(want);
        }
    }

    /// A click reached Hangar, so it is not on the page: the keyboard comes back to Hangar.
    pub fn clicked_outside(&self) {
        #[cfg(windows)]
        if let Some(host) = &self.host {
            host.focus_parent();
        }
    }

    /// Whether a webview exists.
    pub fn built(&self) -> bool {
        #[cfg(windows)]
        return self.host.is_some();
        #[cfg(not(windows))]
        false
    }

    /// Whether the webview shows `page` already.
    pub fn has(&self, page: &Page) -> bool {
        #[cfg(windows)]
        return self.host.as_ref().is_some_and(|h| &h.page == page);
        #[cfg(not(windows))]
        {
            let _ = page;
            false
        }
    }

    /// Drops the webview.
    pub fn clear(&mut self) {
        #[cfg(windows)]
        {
            if let Some(host) = self.host.take() {
                host.set_visible(false);
                host.focus_parent();
            }
        }
        self.shown.set(false);
    }

    /// Builds the webview of `page` as a child of the window `parent`, hidden until the view
    /// places it.
    #[cfg(windows)]
    pub fn build(
        &mut self,
        parent: isize,
        page: &Page,
        state: &std::path::Path,
    ) -> Result<(), String> {
        self.clear();
        self.host = Some(host::Host::build(parent, page, state)?);
        self.apply();
        Ok(())
    }
}

/// Once the page is clicked it holds the keyboard, and Hangar's own keys never reach the
/// window. The page hands these back: Ctrl+B (the session list) and Ctrl+K (Ctrl+K's box).
// Only the Windows webview loads it; elsewhere the page opens in `hangar-view`.
#[cfg_attr(not(windows), allow(dead_code))]
const KEYS_SCRIPT: &str = r#"window.addEventListener('keydown', function (e) {
  if (!e.ctrlKey || e.altKey || e.shiftKey || e.metaKey) return;
  var k = (e.key || '').toLowerCase();
  if (k !== 'b' && k !== 'k') return;
  e.preventDefault();
  e.stopPropagation();
  window.ipc.postMessage('hangar-key:ctrl+' + k);
}, true);"#;

/// The window action a message of [`KEYS_SCRIPT`] asks for. Anything else a page posts is
/// ignored, so a page cannot run any other action.
pub fn page_key(body: &str) -> Option<crate::keymap::Action> {
    match body {
        "hangar-key:ctrl+b" => Some(crate::keymap::Action::ToggleSidebar),
        "hangar-key:ctrl+k" => Some(crate::keymap::Action::Palette),
        _ => None,
    }
}

static PAGE_KEYS: std::sync::OnceLock<
    std::sync::Mutex<Option<std::sync::mpsc::Sender<crate::keymap::Action>>>,
> = std::sync::OnceLock::new();

/// The window keys the page hands back, from now on.
pub fn page_keys() -> std::sync::mpsc::Receiver<crate::keymap::Action> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let slot = PAGE_KEYS.get_or_init(|| std::sync::Mutex::new(None));
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(sender);
    receiver
}

// Only the Windows webview calls it, as above.
#[cfg_attr(not(windows), allow(dead_code))]
fn hand_back(body: &str) {
    let Some(action) = page_key(body) else { return };
    let Some(slot) = PAGE_KEYS.get() else { return };
    if let Some(sender) = slot.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = sender.send(action);
    }
}

/// The window's handle, for the webview's parent: read inside `iced::window::run`.
pub fn parent_handle(window: &dyn iced::window::Window) -> Option<isize> {
    #[cfg(windows)]
    {
        use hangar_view::wry::raw_window_handle::RawWindowHandle;
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
            _ => None,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        None
    }
}

/// Drawn last, over every layer: the frame is complete, so the page shows or hides.
pub struct Settle<'a> {
    pub web: &'a Web,
}

impl<Message> canvas::Program<Message> for Settle<'_> {
    type State = ();

    fn draw(
        &self,
        _: &(),
        _: &iced::Renderer,
        _: &iced::Theme,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        self.web.settle();
        Vec::new()
    }
}

/// The page's place in the viewer's body: draws nothing itself, reports where it is, and
/// gives the keyboard back to Hangar on a click outside the page.
pub struct Place<'a> {
    pub web: &'a Web,
}

impl<Message> canvas::Program<Message> for Place<'_> {
    type State = ();

    fn update(
        &self,
        _: &mut (),
        event: &iced::Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if let iced::Event::Mouse(mouse::Event::ButtonPressed(_)) = event {
            self.web.clicked_outside();
        }
        None
    }

    fn draw(
        &self,
        _: &(),
        _: &iced::Renderer,
        _: &iced::Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        self.web.place(bounds);
        Vec::new()
    }
}

#[cfg(windows)]
mod host {
    use hangar_view::wry::dpi::{LogicalPosition, LogicalSize};
    use hangar_view::wry::raw_window_handle::{
        HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
    };
    use hangar_view::wry::{self, WebContext, WebView};
    use std::num::NonZeroIsize;
    use std::path::Path;
    use std::sync::Once;
    use windows_sys::Win32::Foundation::{HWND, POINT};
    use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, ClientToScreen, GetStockObject};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE,
        SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow, WNDCLASSW, WS_CLIPCHILDREN,
        WS_EX_TOOLWINDOW, WS_POPUP,
    };

    use super::super::{Page, profile_folder};

    /// The window class of the popup that holds the page.
    const CLASS: &str = "HangarArtifactPage";

    /// The webview, the popup it lives in and the profile it was built with.
    pub struct Host {
        pub page: Page,
        view: Option<WebView>,
        _context: WebContext,
        /// Hangar's window, which owns the popup.
        owner: HWND,
        popup: HWND,
    }

    /// A window as a webview's parent.
    struct Parent(NonZeroIsize);

    impl HasWindowHandle for Parent {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let raw = RawWindowHandle::Win32(Win32WindowHandle::new(self.0));
            // SAFETY: the popup this host made; it is destroyed only after the webview in it.
            Ok(unsafe { WindowHandle::borrow_raw(raw) })
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// A hidden, borderless popup owned by `owner`: above it, hidden and minimized with it,
    /// and absent from the taskbar.
    fn popup(owner: HWND) -> Result<HWND, String> {
        static REGISTER: Once = Once::new();
        let class = wide(CLASS);
        // SAFETY: plain Win32 calls with a class name that outlives them; the class's window
        // procedure is the system default and its brush a stock object.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            REGISTER.call_once(|| {
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(DefWindowProcW),
                    hInstance: instance,
                    lpszClassName: class.as_ptr(),
                    hbrBackground: GetStockObject(BLACK_BRUSH),
                    ..std::mem::zeroed()
                };
                RegisterClassW(&wc);
            });
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                1,
                1,
                owner,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            match hwnd.is_null() {
                true => Err("no pude crear la ventana de la página".into()),
                false => Ok(hwnd),
            }
        }
    }

    impl Host {
        pub fn build(parent: isize, page: &Page, state: &Path) -> Result<Host, String> {
            NonZeroIsize::new(parent).ok_or("la ventana no tiene handle")?;
            let owner = parent as HWND;
            let resolved = match page {
                Page::File(file) => hangar_view::Page::file(file).ok_or("el archivo no está")?,
                Page::Url { url, .. } => {
                    hangar_view::Page::remote(url).ok_or("no es una página de claude.ai")?
                }
            };
            let popup = popup(owner)?;
            let holder = Parent(NonZeroIsize::new(popup as isize).ok_or("sin ventana")?);
            let build = |context: &mut WebContext| {
                hangar_view::builder(&resolved, context)
                    .with_initialization_script(super::KEYS_SCRIPT)
                    .with_ipc_handler(|request| super::hand_back(request.body()))
                    .with_visible(true)
                    .with_focused(false)
                    .build_as_child(&holder)
            };
            let mut context = WebContext::new(Some(profile_folder(state, page)));
            let view = match build(&mut context) {
                Ok(view) => view,
                // The same fallback as hangar-view: a folder the engine refuses still leaves
                // one of this process's own.
                Err(e) => {
                    eprintln!("hangar-next: la carpeta del perfil no sirvió ({e}); uso una propia");
                    context = WebContext::new(Some(hangar_view::spare_folder()));
                    match build(&mut context) {
                        Ok(view) => view,
                        Err(e) => {
                            // SAFETY: the popup made above, holding nothing.
                            unsafe { DestroyWindow(popup) };
                            return Err(e.to_string());
                        }
                    }
                }
            };
            Ok(Host { page: page.clone(), view: Some(view), _context: context, owner, popup })
        }

        /// Lays the popup over `rect`, given in logical pixels of Hangar's client area.
        pub fn set_bounds(&self, rect: iced::Rectangle) {
            // SAFETY: both windows live as long as this host.
            let (scale, origin) = unsafe {
                let mut origin = POINT { x: 0, y: 0 };
                ClientToScreen(self.owner, &mut origin);
                (GetDpiForWindow(self.owner).max(96) as f32 / 96.0, origin)
            };
            let x = origin.x + (rect.x * scale).round() as i32;
            let y = origin.y + (rect.y * scale).round() as i32;
            let (w, h) =
                ((rect.width * scale).round() as i32, (rect.height * scale).round() as i32);
            // SAFETY: as above.
            unsafe {
                SetWindowPos(
                    self.popup,
                    std::ptr::null_mut(),
                    x,
                    y,
                    w,
                    h,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            let bounds = wry::Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: LogicalSize::new(rect.width, rect.height).into(),
            };
            if let Some(view) = &self.view
                && let Err(e) = view.set_bounds(bounds)
            {
                eprintln!("hangar-next: no pude ubicar la página: {e}");
            }
        }

        pub fn set_visible(&self, visible: bool) {
            let show = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
            // SAFETY: the popup lives as long as this host.
            unsafe { ShowWindow(self.popup, show) };
        }

        /// The page gives the keyboard back: Hangar's window takes it again.
        pub fn focus_parent(&self) {
            if let Some(view) = &self.view {
                let _ = view.focus_parent();
            }
        }
    }

    impl Drop for Host {
        fn drop(&mut self) {
            // The webview goes before the window it lives in.
            self.view = None;
            // SAFETY: the popup this host made, now empty.
            unsafe { DestroyWindow(self.popup) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_hands_back_only_the_window_keys_it_names() {
        use crate::keymap::Action;
        assert_eq!(page_key("hangar-key:ctrl+b"), Some(Action::ToggleSidebar));
        assert_eq!(page_key("hangar-key:ctrl+k"), Some(Action::Palette));
        for other in ["hangar-key:ctrl+w", "ctrl+b", "", "hangar-key:ctrl+b "] {
            assert_eq!(page_key(other), None, "{other:?}");
        }
        assert!(KEYS_SCRIPT.contains("'hangar-key:ctrl+' + k"), "the script posts what it maps");
    }

    #[test]
    fn the_page_shows_only_where_it_was_drawn_and_nothing_covers_it() {
        let room = Some(Rectangle { x: 200.0, y: 80.0, width: 900.0, height: 600.0 });
        assert!(visible(true, false, room));
        assert!(!visible(false, false, room), "another tab or view is on screen");
        assert!(!visible(true, true, room), "Ctrl+K, a menu or a dialog is over it");
        assert!(!visible(true, false, None), "no room for a page");
    }

    #[test]
    fn the_webview_takes_whole_pixels_and_no_empty_place() {
        let at = Rectangle { x: 200.4, y: 80.6, width: 899.5, height: 600.2 };
        assert_eq!(
            placement(at),
            Some(Rectangle { x: 200.0, y: 81.0, width: 900.0, height: 600.0 })
        );
        assert_eq!(placement(Rectangle { width: 0.3, ..at }), None);
        assert_eq!(placement(Rectangle { height: 0.0, ..at }), None);
    }

    #[test]
    fn a_frame_without_the_place_hides_it_and_a_covered_one_too() {
        let web = Web::default();
        web.begin_frame(1.0);
        web.mark_drawn();
        web.place(Rectangle { x: 10.0, y: 10.0, width: 300.0, height: 200.0 });
        web.end_frame(false);
        assert!(web.wanted());
        web.begin_frame(1.0);
        web.end_frame(false);
        assert!(!web.wanted(), "a frame that did not draw the place hides the page");
        web.begin_frame(1.0);
        web.mark_drawn();
        web.end_frame(true);
        assert!(!web.wanted(), "covered");
        assert!(!web.built() && !web.shown.get(), "no webview: nothing to show");
    }
}
