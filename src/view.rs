//! The popover. A CPU / Memory tab switch over one custom view that draws the chosen tab in
//! `drawRect:`, so there's no view tree or layout engine to run, and AppKit only calls it while
//! the popover is on screen. The tab switch and the Quit Wisp button are the only subviews.
//!
//! Both tabs are the same height and start their process rows at the same y, so the table and
//! footer never jump when switching.
//!
//! Hovering a process row we may quit swaps its icon for a ✕ and, with the pointer on it, the CPU
//! or memory figure for "Quit" (or "Force Quit" while ⌥ is held), and the footer's hint for
//! "⌥ force quit". The armed ✕ is a red disc with a white cross, dimmer while pressed. A click
//! acts on mouse-up, and only if the pointer is still on the ✕ it went down on, so dragging off
//! cancels (the ✕ goes back to grey while off it). The row stays, dimmed and reading "Quitting…",
//! until the process is gone, or "Still running" if it outlasts [`STUCK_AFTER`]. If the request
//! can't be sent the row reads "Couldn't quit" for [`FAILED_FOR`]. A row's quit state wins over
//! "Quit"; only ⌥ still offers "Force Quit". A quit finishes when the process is gone
//! (`kill(pid, 0)`), not when it drops out of the top 8. While a quit is pending and the popover
//! is open, a timer polls for that every [`QUIT_POLL`] and redraws at the deadlines (a confirmation's
//! too), and drops the row of a finished quit at once. With nothing pending there is no timer.
//! Only ⌥ (click, ⌥⌘⌫, VoiceOver's "Force Quit") ever force quits. Force quitting an app, which may
//! hold unsaved work, from the mouse or keyboard first reads "Confirm" for [`CONFIRM_FOR`] and
//! needs a second ⌥-press on the same row, ignored inside the double-click interval of the first
//! (or as a double-click), and the armed row reads "Confirm" only while ⌥ is held; other
//! processes, and VoiceOver's action, go straight through. A request that finds the process
//! already gone counts as a finished quit, not a failure. When a quit finishes, the view asks its owner for a refill of the table (see
//! [`StatsView::set_on_quit_finished`]) rather than waiting for the next sample. On a "Still running" app a plain
//! click, ⌘⌫ or VoiceOver's "Quit" brings the app forward instead, since it is usually waiting on
//! a save dialog, and the armed row reads "Show"; a stuck non-app has no plain action. Processes
//! we may not quit have no ✕: their icon stays (an app's, dimmer at 0.4, or a lock), and on hover
//! or selection the figure gives way to why: "System" (root's, `loginwindow`, `launchd`) or
//! "Other user". Names are primary, except secondary on rows on their way out. A name that
//! doesn't fit is shortened in the middle, and a tooltip on every row gives it in full with the pid.
//!
//! While the pointer is over the rows, new process samples are held and applied when it leaves,
//! so rows never move under a click; only their figures keep updating. Each held sample also
//! checks the shown rows that it no longer lists: one whose process is gone reads "Exited",
//! dimmed, and its ✕ does nothing. A sample that shows a quit finished is applied at once and the
//! pointer's hover is dropped, so the next click needs a fresh mouse move.
//!
//! The view is first responder while the popover is open: ↑/↓ select a row (so does clicking one
//! outside its ✕), ⌘⌫ quits it (⌥⌘⌫ forces; either beeps when it can send nothing), ⌘1/⌘2 switch
//! tabs and Esc closes. ⌘⌫ and ⌥⌘⌫ ignore key auto-repeat. Each tab remembers its own selection, which follows its process across
//! updates. When the process goes away nothing is selected (VoiceOver hears "No selection"), and
//! the next ↓ lands on the row now at its index, ↑ on the one above. A selected row keeps its
//! figure (or its reason, when it can't be quit). The footer's hint follows the selected row's
//! state. Quits are announced to VoiceOver as they start, finish or fail, and ↑/↓ announce the row
//! they land on; its label adds the pid when another listed row has the same name.
//!
//! The CPU figures come from [`CpuUsage::percents`], rounded once so the headline is System plus
//! User, and the headline turns orange, with " · high for 30s" after it, under the menu bar's
//! rule: see [`StatsView::cpu_sustained`]. Memory rows' tooltip and VoiceOver label say the figure
//! is a footprint that includes compressed memory.
//!
//! VoiceOver sees the same layout. Every drawing function reports what it draws, with its frame
//! and a stable [`Key`], to an [`Items`]. `drawRect:` passes a disabled one; `accessibilityChildren`
//! runs the same drawing code once into a throwaway 1-pixel bitmap with a recording one, so the
//! frames and labels can't drift from the drawing and nothing extra runs unless VoiceOver asks.
//! Elements are matched by key, so they survive chips appearing and rows reordering. Purely
//! visual hints (the keyboard hint, the pressure dot on the CPU tab) aren't reported.
//!
//! The 10pt table headers and footer hints use [`small_secondary`], stronger than the system's
//! secondary colour in the light appearance. Status text uses [`warning_text`], [`warning_large`] and [`critical_text`], darker in the light
//! appearance to stay readable; dots keep the system colours. Graph bands, core bars and legend
//! swatches are the system colours tinted by [`tint`], whose alpha follows the appearance and
//! Increase Contrast.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    ffi::c_void,
    ptr::NonNull,
    time::{Duration, Instant},
};

use block2::RcBlock;
use objc2::{
    AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak},
    runtime::{AnyObject, Bool},
    sel,
};
use objc2_app_kit::{
    NSAccessibilityAnnouncementKey, NSAccessibilityAnnouncementRequestedNotification,
    NSAccessibilityCustomAction, NSAccessibilityElement, NSAccessibilityGroupRole,
    NSAccessibilityImageRole, NSAccessibilityLayoutChangedNotification,
    NSAccessibilityPostNotification, NSAccessibilityPostNotificationWithUserInfo,
    NSAccessibilityStaticTextRole, NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSApplicationActivationPolicy, NSBeep, NSBezierPath, NSButton, NSColor,
    NSCompositingOperation, NSControlSize, NSEvent, NSEventModifierFlags, NSFont,
    NSFontAttributeName, NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName,
    NSGraphicsContext, NSImage, NSImageSymbolConfiguration, NSKernAttributeName, NSResponder,
    NSRunningApplication, NSSegmentDistribution, NSSegmentSwitchTracking, NSSegmentedControl,
    NSStringDrawing, NSToolTipTag, NSTrackingArea, NSTrackingAreaOptions, NSView,
    NSViewToolTipOwner, NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSAttributedStringKey, NSDictionary, NSLocale,
    NSMutableAttributedString, NSNumber, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
    NSTimer, ns_string,
};

use crate::{
    cpu::{self, CpuUsage},
    memory::{Memory, Pressure},
    processes::{self, Process, Top},
    sensors::Readings,
    sys,
};

/// Samples kept for each graph. At a 2s interval this is the last 2 minutes.
pub const HISTORY_LEN: usize = 60;
/// The CPU counts as busy when the last 30s (15 samples) averaged at least this much.
const SUSTAINED_CPU: f64 = 0.9;
const SUSTAINED_SAMPLES: usize = HISTORY_LEN / 4;
/// What VoiceOver adds to the CPU figure while it's sustained.
pub const SUSTAINED_LABEL: &str = "high for 30 seconds";
pub const TOP_PROCESSES: usize = 8;

const WIDTH: f64 = 300.0;
const PAD: f64 = 14.0;
const INNER: f64 = WIDTH - 2.0 * PAD;
const GIB: f64 = (1u64 << 30) as f64;
const MIB: f64 = (1u64 << 20) as f64;
/// How long a quit request may take before the row says the process is still running.
const STUCK_AFTER: Duration = Duration::from_secs(5);
/// How long a row says "Couldn't quit".
const FAILED_FOR: Duration = Duration::from_secs(3);
/// How long a row asks to "Confirm" a force quit of an app.
const CONFIRM_FOR: Duration = Duration::from_secs(3);
/// How often a pending quit is checked for the process being gone.
const QUIT_POLL: Duration = Duration::from_millis(300);

// Section heights. `draw_cpu` and `draw_memory` step through the same ones, and both end exactly
// at `ROWS_TOP`: the Memory graph takes whatever height the CPU tab spends on legend, core bars
// and load.
const TABS_HEIGHT: f64 = 24.0;
/// Where drawing starts, under the tab switch.
const TOP: f64 = PAD + TABS_HEIGHT + 12.0;
const HEADER: f64 = 38.0;
const CHIPS: f64 = 28.0;
/// The CPU graph and the gap under it.
const GRAPH: f64 = 80.0;
const LINE: f64 = 18.0;
const LEGEND: f64 = LINE + 4.0;
/// A legend sits this much closer to its graph than to what follows.
const LEGEND_LIFT: f64 = 4.0;
/// Graph wells and row highlights.
const RADIUS: f64 = 5.0;
const CORE_BARS: f64 = 26.0;
/// The bars and the captions under them.
const CORES: f64 = CORE_BARS + 6.0 + LINE;
/// The gap, separator and gap between sections.
const BREAK: f64 = 20.0;
const TABLE_HEADER: f64 = 18.0;
const ROW: f64 = 20.0;
/// Gap, separator, gap and the Quit Wisp button.
const FOOTER: f64 = 6.0 + 1.0 + 8.0 + 20.0 + PAD;

/// Extra space above the load average, which sits apart from the core captions.
const LOAD_GAP: f64 = 4.0;
/// The memory legend is a grid of this many rows.
const MEMORY_LEGEND_ROWS: f64 = 2.0;

/// Between the chips and the process table: graph, legend, cores and load average on the CPU tab.
const BODY: f64 = GRAPH + LEGEND + CORES + LOAD_GAP + LINE + BREAK;
/// Its legend is drawn [`LEGEND_LIFT`] above where it's laid out, which the graph gets back.
const MEMORY_GRAPH: f64 = BODY - MEMORY_LEGEND_ROWS * LINE - BREAK + LEGEND_LIFT;
/// Where the process rows start, and the whole popover's height. The same on both tabs.
const ROWS_TOP: f64 = TOP + HEADER + CHIPS + BODY + TABLE_HEADER;
const HEIGHT: f64 = ROWS_TOP + TOP_PROCESSES as f64 * ROW + FOOTER;
/// The process rows' ✕ / icon column; clicks left of this edge quit.
const QUIT_EDGE: f64 = PAD + 24.0;
/// Where a process row's name starts.
const NAME_X: f64 = PAD + 23.0;
/// VoiceOver's custom actions on a row we may quit, and whether each forces.
const QUIT_ACTIONS: [(&str, bool); 2] = [("Quit", false), ("Force Quit", true)];

const CPU_TIP: &str = "CPU (⌘1)";
const MEMORY_TIP: &str = "Memory (⌘2)";

/// What the Memory column's figure is, since it can top the App figure above it.
const FOOTPRINT_NOTE: &str = "footprint, includes compressed memory";

/// What VoiceOver hears when the selected row's process goes away.
const NO_SELECTION: &str = "No selection";

const KEY_1: u16 = 18;
const KEY_2: u16 = 19;
const KEY_DELETE: u16 = 51;
const KEY_DOWN: u16 = 125;
const KEY_UP: u16 = 126;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Cpu,
    Memory,
}

impl Tab {
    const ALL: [Tab; 2] = [Tab::Cpu, Tab::Memory];

    pub fn index(self) -> isize {
        self as isize
    }

    pub fn from_index(index: isize) -> Self {
        if index == Tab::Memory.index() {
            Tab::Memory
        } else {
            Tab::Cpu
        }
    }
}

pub struct Sample {
    pub cpu: CpuUsage,
    pub memory: Memory,
}

/// A process as listed: with its app's name and icon when it's an app.
struct Row {
    process: Process,
    /// The executable name from `ps`, so a reused pid isn't mistaken for the process it replaced.
    command: String,
    /// The app's icon; processes that aren't apps get a symbol when drawn.
    icon: Option<Retained<NSImage>>,
    /// An app with a UI that can be brought forward, which is where a stuck quit usually waits.
    activatable: bool,
    /// Gone since this list was shown, which only held lists can be.
    exited: bool,
}

impl Row {
    /// Whether a quit request makes sense for this row.
    fn can_quit(&self) -> bool {
        self.process.quittable() && !self.exited
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Hover {
    row: usize,
    /// The process shown in that row, so a click never lands on one that moved in after.
    pid: libc::pid_t,
    on_quit: bool,
}

/// A mouse button held down on a row, until it's released.
#[derive(Clone, Copy)]
struct Press {
    target: Hover,
    /// The pointer is still on the target. Letting go elsewhere cancels.
    inside: bool,
}

/// A tab's keyboard row, by pid so it follows its process when the rows reorder.
#[derive(Clone, Copy, Default)]
struct Selection {
    pid: Option<libc::pid_t>,
    /// Where the selection was when its process went away, which the next ↑/↓ continues from.
    cursor: Option<usize>,
}

/// A force quit of an app waiting for a second ⌥-press.
#[derive(Clone, Copy)]
struct Confirm {
    pid: libc::pid_t,
    at: Instant,
}

/// The longest a second press counts as part of the first one's double-click.
const HASTY_MAX: f64 = 0.5;

impl Confirm {
    fn active(&self) -> bool {
        self.at.elapsed() < CONFIRM_FOR
    }

    /// Armed within the system's double-click interval, so a second press is the first one's
    /// double-click, not a decision. Capped well inside [`CONFIRM_FOR`], since a slow
    /// double-click setting (up to 5s) would otherwise make the confirmation unreachable.
    fn hasty(&self) -> bool {
        self.at.elapsed().as_secs_f64() < NSEvent::doubleClickInterval().min(HASTY_MAX)
    }
}

#[derive(Default)]
struct Model {
    latest: Option<Sample>,
    /// Stacked bottom to top: system, user.
    cpu_history: VecDeque<[f64; 2]>,
    /// Stacked bottom to top, as shares of total memory: app, wired, compressed.
    memory_history: VecDeque<[f64; 3]>,
    readings: Readings,
    by_cpu: Vec<Row>,
    by_memory: Vec<Row>,
    hover: Option<Hover>,
    press: Option<Press>,
    /// Each tab remembers its own selection, indexed by tab.
    selections: [Selection; 2],
    /// Processes we asked to quit, until a sample stops listing them.
    quits: Vec<Quit>,
    confirm: Option<Confirm>,
    /// The newest sample, held while the pointer is over the rows.
    held: Option<Top>,
}

impl Model {
    fn rows(&self, tab: Tab) -> &[Row] {
        match tab {
            Tab::Cpu => &self.by_cpu,
            Tab::Memory => &self.by_memory,
        }
    }

    fn quit_state(&self, pid: libc::pid_t) -> Option<QuitState> {
        self.quits.iter().find(|q| q.pid == pid)?.state()
    }

    /// What a plain quit (⌘⌫, a click, VoiceOver's "Quit") does to this row.
    fn plain_action(&self, row: &Row) -> Option<PlainAction> {
        if !row.can_quit() {
            return None;
        }
        match self.quit_state(row.process.pid) {
            // A request in flight isn't re-sent; a failed one may be retried.
            Some(QuitState::Quitting) => None,
            // It has had its polite request. An app may be waiting on a dialog to show.
            Some(QuitState::Stuck) => row.activatable.then_some(PlainAction::Show),
            _ => Some(PlainAction::Quit),
        }
    }

    /// The row whose ✕ is armed: under the pointer, and not given up on by dragging off it.
    fn armed_row(&self, tab: Tab) -> Option<usize> {
        let hover = self.hover.filter(|h| h.on_quit)?;
        let dragged_off = self.press.is_some_and(|press| !press.inside);
        (self.rows(tab).get(hover.row)?.can_quit() && !dragged_off).then_some(hover.row)
    }

    fn selection(&self, tab: Tab) -> Selection {
        self.selections[tab as usize]
    }

    fn select(&mut self, tab: Tab, pid: Option<libc::pid_t>) {
        self.selections[tab as usize] = Selection { pid, cursor: None };
    }

    /// The index of `tab`'s selected row, if its process is listed.
    fn selected_index(&self, tab: Tab) -> Option<usize> {
        let pid = self.selection(tab).pid?;
        self.rows(tab).iter().position(|r| r.process.pid == pid)
    }

    /// The listed process `pid`, if we may quit it.
    fn quittable(&self, tab: Tab, pid: libc::pid_t) -> Option<&Row> {
        self.rows(tab)
            .iter()
            .find(|r| r.process.pid == pid && r.can_quit())
    }

    fn confirming(&self, pid: libc::pid_t) -> bool {
        self.confirm.is_some_and(|c| c.pid == pid && c.active())
    }

    /// Runs `change` on the rows. A selected row that goes away leaves nothing selected rather
    /// than handing the selection to a process the user didn't pick: its index is kept as the
    /// cursor for the next ↑/↓. Says whether that happened to `shown`'s selection.
    fn keeping_selection(&mut self, shown: Tab, change: impl FnOnce(&mut Self)) -> bool {
        let at = Tab::ALL.map(|tab| self.selected_index(tab));
        change(self);
        let mut lost = false;
        for tab in Tab::ALL {
            if self.selection(tab).pid.is_some() && self.selected_index(tab).is_none() {
                self.selections[tab as usize] = Selection {
                    pid: None,
                    cursor: at[tab as usize],
                };
                lost |= tab == shown;
            }
        }
        lost
    }

    fn pressure(&self) -> Pressure {
        self.latest
            .as_ref()
            .map_or(Pressure::Normal, |s| s.memory.pressure)
    }
}

/// What a plain quit does: asks the process to quit, or brings a stuck app forward.
#[derive(Clone, Copy, PartialEq)]
enum PlainAction {
    Quit,
    Show,
}

/// A quit request, from the moment we sent it (or failed to).
struct Quit {
    pid: libc::pid_t,
    /// For announcing it once the process is gone.
    name: String,
    at: Instant,
    /// The request couldn't be sent.
    failed: bool,
    /// The state last drawn, so the timer redraws when a deadline passes.
    shown: Option<QuitState>,
}

/// What a row's value column says instead of the figure, once we've tried to quit it.
#[derive(Clone, Copy, PartialEq)]
enum QuitState {
    Quitting,
    Stuck,
    Failed,
}

impl QuitState {
    fn text(self) -> &'static str {
        match self {
            Self::Quitting => "Quitting…",
            Self::Stuck => "Still running",
            Self::Failed => "Couldn't quit",
        }
    }
}

impl Quit {
    fn new(pid: libc::pid_t, name: String, failed: bool) -> Self {
        let mut quit = Self {
            pid,
            name,
            at: Instant::now(),
            failed,
            shown: None,
        };
        quit.shown = quit.state();
        quit
    }

    /// Worth polling: a request still inside its "Quitting…" window, or a failure still on show.
    /// Past [`STUCK_AFTER`] the regular samples are quick enough, so the timer can stop.
    fn pending(&self) -> bool {
        matches!(self.state(), Some(QuitState::Quitting | QuitState::Failed))
    }

    /// None once a failure has been shown long enough.
    fn state(&self) -> Option<QuitState> {
        let age = self.at.elapsed();
        match (self.failed, age) {
            (true, age) => (age < FAILED_FOR).then_some(QuitState::Failed),
            (false, age) if age >= STUCK_AFTER => Some(QuitState::Stuck),
            (false, _) => Some(QuitState::Quitting),
        }
    }
}

pub struct Ivars {
    model: RefCell<Model>,
    tab: Cell<Tab>,
    efficiency_cores: usize,
    /// Paint a window background. The popover supplies its own; offscreen snapshots don't.
    opaque: bool,
    tabs: Retained<NSSegmentedControl>,
    quit: Retained<NSButton>,
    /// Closes the popover on Esc.
    on_close: RefCell<Option<Box<dyn Fn()>>>,
    /// Refills the table after a quit finishes.
    on_quit_finished: RefCell<Option<Box<dyn Fn()>>>,
    /// VoiceOver's elements, built when it first asks and kept so its focus survives updates.
    elements: RefCell<Vec<Slot>>,
    /// Polls pending quits and a confirmation's deadline. Only exists while either is pending and
    /// the popover is open.
    quit_timer: RefCell<Option<Retained<NSTimer>>>,
    /// The rows VoiceOver was last told about, so a layout change is posted only when they differ.
    told_rows: RefCell<Vec<libc::pid_t>>,
}

/// What VoiceOver should make of a drawn item.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Text,
    Graph,
    Process,
}

/// Names a drawn item across passes: a kind and, for repeated kinds, a position.
type Key = (&'static str, usize);

/// A drawn item for VoiceOver: where it is, in view coordinates, and what it says.
struct Item {
    key: Key,
    role: Role,
    frame: NSRect,
    label: String,
    /// A process row we may quit, which gets "Quit" and "Force Quit" actions for this pid.
    quit: Option<libc::pid_t>,
    /// The keyboard's row.
    selected: bool,
}

/// An accessibility element for the item with the same key in the last pass.
struct Slot {
    key: Key,
    role: Role,
    /// The pid its custom actions were built for.
    quit: Option<libc::pid_t>,
    element: Retained<NSAccessibilityElement>,
}

/// Collects [`Item`]s while drawing. Disabled, [`Items::add`] costs a branch: labels are built
/// by closures that only run when recording.
struct Items(Option<Vec<Item>>);

impl Items {
    fn off() -> Self {
        Self(None)
    }

    fn add(&mut self, key: Key, role: Role, frame: NSRect, label: impl FnOnce() -> String) {
        self.record(|| Item {
            key,
            role,
            frame,
            label: label(),
            quit: None,
            selected: false,
        });
    }

    fn record(&mut self, item: impl FnOnce() -> Item) {
        if let Some(items) = &mut self.0 {
            items.push(item());
        }
    }
}

define_class!(
    // SAFETY: NSView has no subclassing requirements, and StatsView doesn't implement Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct StatsView;

    impl StatsView {
        // Top-left origin, so layout reads top to bottom.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let ivars = self.ivars();
            if ivars.opaque {
                fill(self.bounds(), &NSColor::windowBackgroundColor(), 0.0);
            }
            draw(
                &ivars.model.borrow(),
                ivars.tab.get(),
                ivars.efficiency_cores,
                &mut Items::off(),
            );
        }

        // The tab switch and the Quit Wisp button are real views, so they stay in the children,
        // around the drawn items, in visual order.
        #[unsafe(method_id(accessibilityChildren))]
        fn accessibility_children(&self) -> Retained<NSArray> {
            self.accessibility_elements()
        }

        // The popover's first click should hit a ✕, not just focus the window.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if !self.handle_key(event) {
                // Routes Esc to cancelOperation:, and beeps at keys nothing wants.
                self.interpretKeyEvents(&NSArray::from_slice(&[event]));
            }
        }

        // ⌥ switches "Quit" to "Force Quit" on an armed row.
        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, _event: &NSEvent) {
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(cancelOperation:))]
        fn cancel_operation(&self, _sender: Option<&AnyObject>) {
            if let Some(close) = &*self.ivars().on_close.borrow() {
                close();
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.set_hover(self.hover_at(event));
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.set_hover(None);
        }

        // Only act on what's drawn under the pointer: the list is held while the pointer is over
        // it, but a stale ✕ must still never reach another process. Mouse-down arms the target;
        // mouse-up acts if the pointer is still on it.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let at = self.hover_at(event);
            let mut model = self.ivars().model.borrow_mut();
            model.press = model
                .hover
                .filter(|&hover| Some(hover) == at)
                .map(|target| Press {
                    target,
                    inside: true,
                });
            drop(model);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let at = self.hover_at(event);
            if let Some(press) = &mut self.ivars().model.borrow_mut().press {
                press.inside = Some(press.target) == at;
            }
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let at = self.hover_at(event);
            let (press, hover) = {
                let mut model = self.ivars().model.borrow_mut();
                (model.press.take(), model.hover)
            };
            self.setNeedsDisplay(true);
            let Some(target) = press.map(|p| p.target).filter(|&t| Some(t) == at && hover == at)
            else {
                return;
            };
            let can_quit = {
                let model = self.ivars().model.borrow();
                let rows = model.rows(self.ivars().tab.get());
                rows.get(target.row).is_some_and(Row::can_quit)
            };
            if target.on_quit && can_quit {
                let force = event.modifierFlags().contains(NSEventModifierFlags::Option);
                // A plain double-click's second click never counts. A forced one goes on to the
                // confirm, whose own guard is capped, since a slow double-click setting would
                // otherwise count every confirming click as part of a double-click.
                if force || event.clickCount() <= 1 {
                    self.request_quit(target.pid, force);
                }
            } else {
                let tab = self.ivars().tab.get();
                self.ivars().model.borrow_mut().select(tab, Some(target.pid));
            }
        }
    }

    unsafe impl NSObjectProtocol for StatsView {}

    unsafe impl NSViewToolTipOwner for StatsView {
        // A row's full name and pid, which tells apart processes with the same name; `row` is
        // its index.
        #[unsafe(method_id(view:stringForToolTip:point:userData:))]
        fn tooltip(
            &self,
            _view: &NSView,
            _tag: NSToolTipTag,
            _point: NSPoint,
            row: *mut c_void,
        ) -> Retained<NSString> {
            let model = self.ivars().model.borrow();
            let tab = self.ivars().tab.get();
            let text = model.rows(tab).get(row as usize).map(|r| {
                let note = if tab == Tab::Memory {
                    format!("\nMemory {FOOTPRINT_NOTE}")
                } else {
                    String::new()
                };
                format!("{}\npid {}{note}", r.process.name, r.process.pid)
            });
            NSString::from_str(&text.unwrap_or_default())
        }
    }
);

impl StatsView {
    pub fn new(mtm: MainThreadMarker, opaque: bool) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            model: RefCell::default(),
            tab: Cell::new(Tab::Cpu),
            efficiency_cores: cpu::efficiency_core_count(),
            opaque,
            tabs: tab_switch(mtm),
            quit: quit_button(mtm),
            on_close: RefCell::default(),
            on_quit_finished: RefCell::default(),
            elements: RefCell::default(),
            quit_timer: RefCell::default(),
            told_rows: RefCell::default(),
        });
        let frame = rect(0.0, 0.0, WIDTH, HEIGHT);
        // SAFETY: initWithFrame: is NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.addSubview(&this.ivars().tabs);
        this.addSubview(&this.ivars().quit);

        let options = NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        let owner: &AnyObject = &this;
        // SAFETY: the view handles mouseMoved: and mouseExited:, and the area never outlives it.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(owner),
                None,
            )
        };
        this.addTrackingArea(&area);
        this.set_tab(Tab::Cpu);
        this
    }

    /// The CPU / Memory switch. Its owner sets the target, since switching resizes the popover.
    pub fn tabs(&self) -> &NSSegmentedControl {
        &self.ivars().tabs
    }

    /// What Esc does.
    pub fn set_on_close(&self, close: impl Fn() + 'static) {
        self.ivars().on_close.replace(Some(Box::new(close)));
    }

    /// What happens when a quit finishes (the process is gone) while the popover is open.
    pub fn set_on_quit_finished(&self, finished: impl Fn() + 'static) {
        self.ivars()
            .on_quit_finished
            .replace(Some(Box::new(finished)));
    }

    /// Makes this the first responder, so it gets the keys. Needs the view to be in a window.
    pub fn focus(&self) {
        if let Some(window) = self.window() {
            let responder: &NSResponder = self;
            window.makeFirstResponder(Some(responder));
        }
    }

    /// Shows `tab` and resizes to fit it.
    pub fn set_tab(&self, tab: Tab) {
        self.drop_pointer();
        let ivars = self.ivars();
        ivars.tab.set(tab);
        ivars.tabs.setSelectedSegment(tab.index());
        let pressure = ivars.model.borrow().pressure();
        self.show_pressure_dot(pressure);
        self.setFrameSize(NSSize::new(WIDTH, HEIGHT));
        let size = ivars.quit.frame().size;
        ivars.quit.setFrameOrigin(NSPoint::new(
            WIDTH - PAD - size.width,
            HEIGHT - PAD - size.height,
        ));
        // Clicking the switch makes it first responder; the keys belong to the view.
        self.focus();
        self.rows_changed();
        self.setNeedsDisplay(true);
        // A different set of items, so VoiceOver should look again.
        self.post_layout_changed();
    }

    /// Forgets the pointer, applying any held sample. For tab switches, when what it pointed at
    /// is stale; each tab keeps its keyboard row.
    fn drop_pointer(&self) {
        self.set_hover(None);
        self.ivars().model.borrow_mut().press = None;
    }

    /// Forgets the pointer, every tab's keyboard row and any confirmation. For opening, when
    /// whatever they pointed at belongs to the last visit.
    pub fn reset_interaction(&self) {
        self.drop_pointer();
        let mut model = self.ivars().model.borrow_mut();
        model.selections = Default::default();
        model.confirm = None;
        drop(model);
        self.sync_quit_timer();
    }

    pub fn record(&self, sample: Sample) {
        let mut model = self.ivars().model.borrow_mut();
        let (cpu, memory) = (&sample.cpu, &sample.memory);
        push(&mut model.cpu_history, [cpu.system, cpu.user]);
        let share = |bytes: u64| bytes as f64 / memory.total as f64;
        push(
            &mut model.memory_history,
            [
                share(memory.app),
                share(memory.wired),
                share(memory.compressed),
            ],
        );
        let pressure = sample.memory.pressure;
        let pressure_changed = model.pressure() != pressure;
        model.latest = Some(sample);
        // The segment image changes with the model released, in case AppKit asks VoiceOver.
        drop(model);
        if pressure_changed {
            self.show_pressure_dot(pressure);
        }
        self.setNeedsDisplay(true);
    }

    /// Marks the Memory segment with the pressure's colour, except on the Memory tab, whose own
    /// chip says it.
    fn show_pressure_dot(&self, pressure: Pressure) {
        let ivars = self.ivars();
        let dot = (ivars.tab.get() != Tab::Memory)
            .then(|| pressure_dot(pressure))
            .flatten();
        ivars
            .tabs
            .setImage_forSegment(dot.as_deref(), Tab::Memory.index());
        let tip = pressure_phrase(pressure).map_or(MEMORY_TIP.into(), |phrase| {
            format!("{MEMORY_TIP}, {phrase}")
        });
        ivars
            .tabs
            .setToolTip_forSegment(Some(&NSString::from_str(&tip)), Tab::Memory.index());
    }

    /// Whether the CPU averaged [`SUSTAINED_CPU`] or more over the last [`SUSTAINED_SAMPLES`]
    /// samples. The menu bar and the popover's headline both turn orange on it.
    pub fn cpu_sustained(&self) -> bool {
        sustained(&self.ivars().model.borrow().cpu_history)
    }

    /// Forgets temperature and frequency, so reopening doesn't flash values from the last visit.
    pub fn clear_readings(&self) {
        self.ivars().model.borrow_mut().readings = Readings::default();
    }

    pub fn set_readings(&self, readings: Readings) {
        let mut model = self.ivars().model.borrow_mut();
        model.readings = Readings {
            // Frequency is an average since the previous sample, so the first sample after
            // opening has none. Keep showing the last one rather than flicker.
            frequency: readings.frequency.or(model.readings.frequency),
            ..readings
        };
        self.setNeedsDisplay(true);
    }

    /// Shows a new process sample, unless the pointer is over the rows: then it waits for the
    /// pointer to leave. A sample that shows a quit finished doesn't wait: the finished row goes
    /// now, and the pointer's hover with it, so the next click needs a fresh mouse move.
    pub fn set_processes(&self, top: Top) {
        let mut model = self.ivars().model.borrow_mut();
        let finished = model
            .quits
            .iter()
            .any(|q| !q.failed && !top.lists(q.pid) && !processes::is_alive(q.pid));
        let held = model.hover.is_some() && !finished;
        let announcements = if held {
            refresh_figures(&mut model, &top);
            model.held = Some(top);
            Vec::new()
        } else {
            model.hover = None;
            model.held = None;
            self.apply(&mut model, top)
        };
        drop(model);
        if !held {
            self.rows_changed();
        }
        self.setNeedsDisplay(true);
        self.announce_all(&announcements);
    }

    /// Shows `top`, and returns what to announce: the quits that finished (processes it no
    /// longer lists that are gone; one that's unlisted but alive is dropped without a word) and a
    /// selection that went away.
    /// Announcing waits for the caller to release the model, since VoiceOver may ask for the
    /// elements.
    fn apply(&self, model: &mut Model, top: Top) -> Vec<String> {
        let by_cpu = Self::rows(top.cpu, model);
        let by_memory = Self::rows(top.memory, model);
        let tab = self.ivars().tab.get();
        let lost = model.keeping_selection(tab, |model| {
            model.by_cpu = by_cpu;
            model.by_memory = by_memory;
        });

        let listed = |pid| {
            model
                .by_cpu
                .iter()
                .chain(&model.by_memory)
                .any(|r| r.process.pid == pid)
        };
        let (still_listed, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut model.quits)
            .into_iter()
            .partition(|q| listed(q.pid));
        model.quits = still_listed;

        // Rows can shift under a still pointer, and no mouse event will say so.
        let rows = model.rows(tab);
        model.hover = model
            .hover
            .filter(|h| rows.get(h.row).is_some_and(|r| r.process.pid == h.pid));

        let quit = gone
            .into_iter()
            .filter(|q| !q.failed && !processes::is_alive(q.pid))
            .map(|q| format!("{} quit", q.name));
        quit.chain(lost.then(|| NO_SELECTION.to_owned())).collect()
    }

    /// Names and icons each process, reusing the previous lookup for processes already listed.
    fn rows(processes: Vec<Process>, previous: &Model) -> Vec<Row> {
        processes
            .into_iter()
            .map(|process| {
                let mut known = previous.by_cpu.iter().chain(&previous.by_memory);
                if let Some(row) =
                    known.find(|r| r.process.pid == process.pid && r.command == process.name)
                {
                    let name = row.process.name.clone();
                    return Row {
                        command: row.command.clone(),
                        process: Process { name, ..process },
                        icon: row.icon.clone(),
                        activatable: row.activatable,
                        exited: false,
                    };
                }
                let app =
                    NSRunningApplication::runningApplicationWithProcessIdentifier(process.pid);
                let name = app.as_ref().and_then(|app| app.localizedName());
                let activatable = app.as_ref().is_some_and(|app| {
                    app.activationPolicy() != NSApplicationActivationPolicy::Prohibited
                });
                // Daemons and helpers outside an .app get a generic executable icon; the terminal
                // symbol reads lighter, so only .app bundles keep theirs.
                let icon = app
                    .filter(|app| {
                        app.bundleURL()
                            .and_then(|url| url.pathExtension())
                            .is_some_and(|ext| ext.to_string() == "app")
                    })
                    .and_then(|app| app.icon());
                Row {
                    command: process.name.clone(),
                    icon,
                    activatable,
                    exited: false,
                    process: Process {
                        name: name.map_or(process.name.clone(), |n| n.to_string()),
                        ..process
                    },
                }
            })
            .collect()
    }

    /// For `--snapshot --hover`: the pointer on the ✕ of the first process we may quit.
    pub fn hover_first_quit(&self) {
        let hover = {
            let model = self.ivars().model.borrow();
            let rows = model.rows(self.ivars().tab.get());
            rows.iter()
                .position(|r| r.process.quittable())
                .map(|row| Hover {
                    row,
                    pid: rows[row].process.pid,
                    on_quit: true,
                })
        };
        self.set_hover(hover);
    }

    fn hover_at(&self, event: &NSEvent) -> Option<Hover> {
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        let tab = self.ivars().tab.get();
        let model = self.ivars().model.borrow();
        // Until the first sample, only "Collecting…" is drawn, so there are no rows to hit.
        if model.latest.is_none()
            || point.y < ROWS_TOP
            || !(PAD - 5.0..=WIDTH - PAD + 5.0).contains(&point.x)
        {
            return None;
        }
        let row = ((point.y - ROWS_TOP) / ROW) as usize;
        model.rows(tab).get(row).map(|r| Hover {
            row,
            pid: r.process.pid,
            on_quit: point.x < QUIT_EDGE,
        })
    }

    fn set_hover(&self, hover: Option<Hover>) {
        let mut model = self.ivars().model.borrow_mut();
        if model.hover == hover {
            return;
        }
        model.hover = hover;
        let tab = self.ivars().tab.get();
        let mut announcements = Vec::new();
        let mut applied = false;
        match hover {
            // The pointer takes over from the keyboard, unless it's on the selected row.
            Some(hover) if model.selection(tab).pid != Some(hover.pid) => model.select(tab, None),
            Some(_) => {}
            None => {
                if let Some(top) = model.held.take() {
                    announcements = self.apply(&mut model, top);
                    applied = true;
                }
            }
        }
        drop(model);
        if applied {
            self.rows_changed();
        }
        self.setNeedsDisplay(true);
        self.announce_all(&announcements);
    }

    /// Asks `pid` to quit, if it's a listed process we may quit, and marks its row. Only `force`
    /// ever force quits. A row already quitting only takes a force; so does a stuck one, except
    /// that a stuck app is brought forward instead, to show the dialog it's waiting on. Says
    /// whether the request was sent. Every way to quit, from mouse to VoiceOver, comes through here.
    fn quit_process(&self, pid: libc::pid_t, force: bool) -> bool {
        let (name, show) = {
            let model = self.ivars().model.borrow();
            let Some(row) = model.quittable(self.ivars().tab.get(), pid) else {
                return false;
            };
            let show = match (model.plain_action(row), force) {
                (None, false) => return false,
                (Some(PlainAction::Show), false) => true,
                _ => false,
            };
            (row.process.name.clone(), show)
        };
        if show {
            let shown = processes::activate(pid);
            if shown {
                self.announce(&format!("Showing {name}"));
            }
            return shown;
        }
        // A process that exited before the request landed is a finished quit, not a failure.
        let sent = processes::quit(pid, force);
        let failed = !sent && processes::is_alive(pid);
        let announcement = format!(
            "{} {name}",
            if failed { "Couldn't quit" } else { "Quitting" }
        );
        let mut model = self.ivars().model.borrow_mut();
        model.quits.retain(|q| q.pid != pid);
        model.quits.push(Quit::new(pid, name, failed));
        model.confirm = None;
        drop(model);
        self.sync_quit_timer();
        self.setNeedsDisplay(true);
        self.announce(&announcement);
        !failed
    }

    /// A quit from the mouse or keyboard. Force quitting an app, which may hold unsaved work,
    /// first asks for a second ⌥-press on the same row within [`CONFIRM_FOR`] (one inside the
    /// double-click interval of the first is ignored); anything else, and VoiceOver's "Force
    /// Quit" action, goes straight to [`Self::quit_process`]. Says whether it did something.
    fn request_quit(&self, pid: libc::pid_t, force: bool) -> bool {
        let asking = {
            let model = self.ivars().model.borrow();
            let app = model.quittable(self.ivars().tab.get(), pid);
            app.filter(|row| force && row.activatable).map(|row| {
                (
                    row.process.name.clone(),
                    model.confirm.filter(|c| c.pid == pid && c.active()),
                )
            })
        };
        let Some((name, confirm)) = asking else {
            return self.quit_process(pid, force);
        };
        match confirm {
            Some(confirm) if confirm.hasty() => return true,
            Some(_) => return self.quit_process(pid, force),
            None => {}
        }
        self.ivars().model.borrow_mut().confirm = Some(Confirm {
            pid,
            at: Instant::now(),
        });
        self.sync_quit_timer();
        self.setNeedsDisplay(true);
        self.announce(&format!("Force quit {name}? Press again to confirm"));
        true
    }

    /// Runs while a quit or a confirmation is pending: drops the rows of quits that finished,
    /// and redraws when a quit or confirmation passes a deadline. Stops the timer when nothing is
    /// pending any more.
    fn check_quits(&self) {
        let tab = self.ivars().tab.get();
        let mut model = self.ivars().model.borrow_mut();
        let expired = model.confirm.take_if(|c| !c.active()).is_some();
        let (gone, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut model.quits)
            .into_iter()
            .partition(|q| !q.failed && !processes::is_alive(q.pid));
        model.quits = rest;
        let mut redraw = expired || !gone.is_empty();
        for quit in &mut model.quits {
            let state = quit.state();
            redraw |= std::mem::replace(&mut quit.shown, state) != state;
        }
        let mut lost = false;
        if !gone.is_empty() {
            // As when a sample shows a quit finished: the next click needs a fresh mouse move.
            model.hover = None;
            model.press = None;
            lost = model.keeping_selection(tab, |model| {
                for rows in [&mut model.by_cpu, &mut model.by_memory] {
                    rows.retain(|r| !gone.iter().any(|q| q.pid == r.process.pid));
                }
            });
        }
        drop(model);
        if !gone.is_empty() {
            self.rows_changed();
        }
        if redraw {
            self.setNeedsDisplay(true);
        }
        self.sync_quit_timer();
        let finished = !gone.is_empty();
        for quit in gone {
            self.announce(&format!("{} quit", quit.name));
        }
        if lost {
            self.announce(NO_SELECTION);
        }
        // The rows left are one short of a full table until the next sample.
        if finished && let Some(refill) = &*self.ivars().on_quit_finished.borrow() {
            refill();
        }
    }

    /// Runs the timer exactly while a quit or a confirmation is pending.
    fn sync_quit_timer(&self) {
        let ivars = self.ivars();
        let pending = {
            let model = ivars.model.borrow();
            model.confirm.is_some() || model.quits.iter().any(Quit::pending)
        };
        if !pending {
            self.stop_quit_timer();
        } else if ivars.quit_timer.borrow().is_none() {
            let view = Weak::new(self);
            let poll = RcBlock::new(move |_timer: NonNull<NSTimer>| {
                if let Some(view) = view.load() {
                    view.check_quits();
                }
            });
            // SAFETY: the block runs on the main thread, which is where the timer is scheduled.
            let timer = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_repeats_block(
                    QUIT_POLL.as_secs_f64(),
                    true,
                    &poll,
                )
            };
            ivars.quit_timer.replace(Some(timer));
        }
    }

    /// For when the popover closes, whatever is still pending.
    pub fn stop_quit_timer(&self) {
        if let Some(timer) = self.ivars().quit_timer.take() {
            timer.invalidate();
        }
    }

    /// One tooltip rectangle per row on this tab, for the names that don't fit. The rows' index
    /// goes in the user data, and the tooltip method decides whether there's anything to say.
    /// After the shown rows change: rebuilds their tooltips, and tells VoiceOver to look again
    /// when different processes are listed (not every tick, when only figures move). Called with
    /// the model released, since VoiceOver may ask for the elements straight away.
    fn rows_changed(&self) {
        self.refresh_tooltips();
        let tab = self.ivars().tab.get();
        let pids: Vec<_> = self
            .ivars()
            .model
            .borrow()
            .rows(tab)
            .iter()
            .map(|r| r.process.pid)
            .collect();
        if *self.ivars().told_rows.borrow() != pids {
            self.ivars().told_rows.replace(pids);
            self.post_layout_changed();
        }
    }

    fn post_layout_changed(&self) {
        let this: &AnyObject = self;
        // SAFETY: the view is a valid accessibility element to post for.
        unsafe { NSAccessibilityPostNotification(this, NSAccessibilityLayoutChangedNotification) };
    }

    fn refresh_tooltips(&self) {
        self.removeAllToolTips();
        let tab = self.ivars().tab.get();
        let count = self.ivars().model.borrow().rows(tab).len();
        let owner: &AnyObject = self;
        for row in 0..count {
            let frame = rect(
                NAME_X,
                ROWS_TOP + row as f64 * ROW,
                WIDTH - PAD - NAME_X,
                ROW,
            );
            // SAFETY: the view implements view:stringForToolTip:point:userData: and outlives its
            // tooltips; the user data is an index, never dereferenced.
            unsafe { self.addToolTipRect_owner_userData(frame, owner, row as *mut c_void) };
        }
    }

    fn announce_all(&self, announcements: &[String]) {
        for text in announcements {
            self.announce(text);
        }
    }

    /// Has VoiceOver say `text`.
    fn announce(&self, text: &str) {
        let text = NSString::from_str(text);
        let value: &AnyObject = &text;
        let this: &AnyObject = self;
        // SAFETY: AppKit's statics are initialised before main runs; the key takes a string.
        unsafe {
            let info = NSDictionary::from_slices(&[NSAccessibilityAnnouncementKey], &[value]);
            NSAccessibilityPostNotificationWithUserInfo(
                this,
                NSAccessibilityAnnouncementRequestedNotification,
                Some(&info),
            );
        }
    }

    /// The items the current tab draws, from a drawing pass into a bitmap that's thrown away.
    fn drawn_items(&self) -> Vec<Item> {
        let ivars = self.ivars();
        let mut items = Items(Some(Vec::new()));
        if let Some(bitmap) = self.bitmapImageRepForCachingDisplayInRect(rect(0.0, 0.0, 1.0, 1.0))
            && let Some(context) = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)
        {
            NSGraphicsContext::saveGraphicsState_class();
            NSGraphicsContext::setCurrentContext(Some(&context));
            draw(
                &ivars.model.borrow(),
                ivars.tab.get(),
                ivars.efficiency_cores,
                &mut items,
            );
            NSGraphicsContext::restoreGraphicsState_class();
        }
        items.0.unwrap_or_default()
    }

    /// The accessibility children: the tab switch, the drawn items, then Quit Wisp. An element is
    /// reused for the item with its key, with a new label and frame, so VoiceOver keeps its place.
    fn accessibility_elements(&self) -> Retained<NSArray> {
        let ivars = self.ivars();
        let items = self.drawn_items();
        let mut elements = ivars.elements.borrow_mut();
        let mut previous: HashMap<Key, Slot> =
            elements.drain(..).map(|slot| (slot.key, slot)).collect();
        *elements = items
            .iter()
            .map(|item| {
                match previous
                    .remove(&item.key)
                    .filter(|slot| slot.role == item.role)
                {
                    Some(mut slot) => {
                        self.update(&mut slot, item);
                        slot
                    }
                    None => self.slot(item),
                }
            })
            .collect();
        let (tabs, quit): (&AnyObject, &AnyObject) = (&ivars.tabs, &ivars.quit);
        let drawn = elements.iter().map(|slot| -> &AnyObject { &slot.element });
        let children: Vec<&AnyObject> = [tabs].into_iter().chain(drawn).chain([quit]).collect();
        NSArray::from_slice(&children)
    }

    fn slot(&self, item: &Item) -> Slot {
        let element = NSAccessibilityElement::new();
        let parent: &AnyObject = self;
        // SAFETY: AppKit's role statics are initialised before main runs.
        let role = unsafe {
            match item.role {
                Role::Text => NSAccessibilityStaticTextRole,
                Role::Graph => NSAccessibilityImageRole,
                Role::Process => NSAccessibilityGroupRole,
            }
        };
        // SAFETY: both setters take an object; the parent is the view that owns the element.
        unsafe {
            let _: () = msg_send![&element, setAccessibilityParent: parent];
            let _: () = msg_send![&element, setAccessibilityRole: role];
        }
        let mut slot = Slot {
            key: item.key,
            role: item.role,
            quit: None,
            element,
        };
        self.update(&mut slot, item);
        slot
    }

    /// Gives the element the item's label, frame and selection, and its quit actions, named in
    /// its help, for the item's pid if that changed.
    fn update(&self, slot: &mut Slot, item: &Item) {
        if slot.quit != item.quit {
            let actions: Vec<_> = item
                .quit
                .into_iter()
                .flat_map(|pid| {
                    QUIT_ACTIONS.map(|(name, force)| self.quit_action(name, pid, force))
                })
                .collect();
            let actions = NSArray::from_retained_slice(&actions);
            let help = item.quit.map(|_| {
                let names = QUIT_ACTIONS.map(|(name, _)| name);
                NSString::from_str(&format!("Actions: {}", names.join(", ")))
            });
            // SAFETY: the setters take an array of custom actions and an optional string.
            unsafe {
                let _: () = msg_send![&slot.element, setAccessibilityCustomActions: &*actions];
                let _: () = msg_send![&slot.element, setAccessibilityHelp: help.as_deref()];
            }
            slot.quit = item.quit;
        }
        place(&slot.element, item);
    }

    /// Routes through `quit_process`, so it shares the quit flow, its deny-list and its
    /// "Quitting…" state. The handler holds the view weakly, since the elements it hangs off are the view's own.
    fn quit_action(
        &self,
        name: &str,
        pid: libc::pid_t,
        force: bool,
    ) -> Retained<NSAccessibilityCustomAction> {
        let view = Weak::new(self);
        let handler = RcBlock::new(move || {
            Bool::new(
                view.load()
                    .is_some_and(|view| view.quit_process(pid, force)),
            )
        });
        NSAccessibilityCustomAction::initWithName_handler(
            NSAccessibilityCustomAction::alloc(),
            &NSString::from_str(name),
            Some(&handler),
        )
    }

    fn handle_key(&self, event: &NSEvent) -> bool {
        let flags = event.modifierFlags();
        let command = flags.contains(NSEventModifierFlags::Command);
        let force = flags.contains(NSEventModifierFlags::Option);
        match (command, event.keyCode()) {
            (false, KEY_UP) => self.move_selection(-1),
            (false, KEY_DOWN) => self.move_selection(1),
            // Holding the key mustn't repeat the quit, or confirm a force quit by itself.
            (true, KEY_DELETE) if event.isARepeat() => {}
            (true, KEY_DELETE) => {
                let selected = {
                    let model = self.ivars().model.borrow();
                    model.selection(self.ivars().tab.get()).pid
                };
                if !selected.is_some_and(|pid| self.request_quit(pid, force)) {
                    NSBeep();
                }
            }
            (true, KEY_1) => self.select_tab(Tab::Cpu),
            (true, KEY_2) => self.select_tab(Tab::Memory),
            _ => return false,
        }
        true
    }

    /// Moves the keyboard's row by `step`, starting from the end it's heading away from.
    fn move_selection(&self, step: isize) {
        // The pointer may still be over the rows; the keyboard takes over from it.
        self.set_hover(None);
        let tab = self.ivars().tab.get();
        let mut model = self.ivars().model.borrow_mut();
        let rows = model.rows(tab);
        let Some(last) = rows.len().checked_sub(1) else {
            return;
        };
        let next = match (model.selected_index(tab), model.selection(tab).cursor) {
            (Some(i), _) => i.saturating_add_signed(step).min(last),
            // The selection went away: land on the row now at its index, or the one above.
            (None, Some(cursor)) if step > 0 => cursor.min(last),
            (None, Some(cursor)) => cursor.saturating_sub(1).min(last),
            (None, None) if step > 0 => 0,
            (None, None) => last,
        };
        let pid = rows[next].process.pid;
        let label = row_label(&model, tab, &rows[next]);
        model.select(tab, Some(pid));
        drop(model);
        self.setNeedsDisplay(true);
        self.announce(&label);
    }

    /// Switches tabs the way a click on the switch does, so the controller handles both alike.
    fn select_tab(&self, tab: Tab) {
        let tabs = &self.ivars().tabs;
        tabs.setSelectedSegment(tab.index());
        // SAFETY: the control's own action, sent to its own target, as a click would.
        unsafe { tabs.sendAction_to(tabs.action(), tabs.target().as_deref()) };
    }
}

fn tab_switch(mtm: MainThreadMarker) -> Retained<NSSegmentedControl> {
    let labels = NSArray::from_slice(&[ns_string!("CPU"), ns_string!("Memory")]);
    // SAFETY: no target or action yet; the owner sets both.
    let tabs = unsafe {
        NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
            &labels,
            NSSegmentSwitchTracking::SelectOne,
            None,
            None,
            mtm,
        )
    };
    tabs.setSegmentDistribution(NSSegmentDistribution::FillEqually);
    for (tab, tip) in [(Tab::Cpu, CPU_TIP), (Tab::Memory, MEMORY_TIP)] {
        tabs.setToolTip_forSegment(Some(&NSString::from_str(tip)), tab.index());
    }
    tabs.setFrame(rect(PAD, PAD, INNER, TABS_HEIGHT));
    tabs
}

const DOT: f64 = 7.0;
const DOT_GAP: f64 = 4.0;

/// What colour alone says about the memory pressure, for VoiceOver and tooltips.
pub fn pressure_phrase(pressure: Pressure) -> Option<&'static str> {
    match pressure {
        Pressure::Normal => None,
        Pressure::Warning => Some("memory pressure warning"),
        Pressure::Critical => Some("memory pressure critical"),
    }
}

/// The Memory segment's mark when pressure isn't normal: a dot in the pressure chip's colour.
fn pressure_dot(pressure: Pressure) -> Option<Retained<NSImage>> {
    let description = pressure_phrase(pressure)?;
    let color = match pressure {
        Pressure::Critical => NSColor::systemRedColor(),
        _ => NSColor::systemOrangeColor(),
    };
    // The transparent margin on the right is the gap to the segment's label.
    let draw = RcBlock::new(move |_frame: NSRect| {
        fill(rect(0.0, 0.0, DOT, DOT), &color, DOT / 2.0);
        Bool::YES
    });
    let size = NSSize::new(DOT + DOT_GAP, DOT);
    let dot = NSImage::imageWithSize_flipped_drawingHandler(size, false, &draw);
    dot.setAccessibilityDescription(Some(&NSString::from_str(description)));
    Some(dot)
}

/// ⌘Q works while the popover is open, since a menu bar app has no main menu to carry it.
fn quit_button(mtm: MainThreadMarker) -> Retained<NSButton> {
    let app = NSApplication::sharedApplication(mtm);
    let target: &AnyObject = &app;
    // SAFETY: NSApplication responds to terminate:, and it outlives the button.
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            ns_string!("Quit Wisp"),
            Some(target),
            Some(sel!(terminate:)),
            mtm,
        )
    };
    button.setControlSize(NSControlSize::Small);
    button.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    button.setKeyEquivalent(ns_string!("q"));
    button.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
    button.sizeToFit();
    button
}

/// Updates the figures of the rows shown from a newer `top`, leaving their order and membership
/// alone. A row `top` doesn't list keeps its last figures, and is marked exited if its process
/// is gone.
fn refresh_figures(model: &mut Model, top: &Top) {
    for row in model.by_cpu.iter_mut().chain(&mut model.by_memory) {
        let mut fresh = top.cpu.iter().chain(&top.memory);
        let fresh = fresh.find(|p| p.pid == row.process.pid && p.name == row.command);
        row.exited = fresh.is_none() && !processes::is_alive(row.process.pid);
        if let Some(fresh) = fresh {
            row.process.cpu = fresh.cpu;
            row.process.memory = fresh.memory;
        }
    }
}

fn is_dark(appearance: &NSAppearance) -> bool {
    // SAFETY: AppKit's appearance-name statics are initialised before main runs.
    unsafe {
        let names = NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]);
        appearance
            .bestMatchFromAppearancesWithNames(&names)
            .is_some_and(|name| *name == *NSAppearanceNameDarkAqua)
    }
}

/// The alpha of tinted fills (graph bands, core bars, legend swatches) in the appearance being
/// drawn: stronger in dark mode, where translucent colours sink into the background, and
/// strongest with Increase Contrast. Read at draw time, so it follows the settings live.
fn tint_alpha() -> f64 {
    if NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast() {
        0.85
    } else if is_dark(&NSAppearance::currentDrawingAppearance()) {
        0.65
    } else {
        0.55
    }
}

/// `color` as a tinted fill.
fn tint(color: &NSColor) -> Retained<NSColor> {
    color.colorWithAlphaComponent(tint_alpha())
}

/// A colour that is `light()` in the light appearance and `dark()` in the dark one.
fn dynamic(
    light: impl Fn() -> Retained<NSColor> + 'static,
    dark: fn() -> Retained<NSColor>,
) -> Retained<NSColor> {
    let provider = RcBlock::new(move |appearance: NonNull<NSAppearance>| {
        // SAFETY: AppKit passes a live appearance.
        let color = if is_dark(unsafe { appearance.as_ref() }) {
            dark()
        } else {
            light()
        };
        NonNull::new(Retained::autorelease_ptr(color)).expect("a colour")
    });
    // SAFETY: the provider returns a valid, autoreleased colour.
    unsafe { NSColor::colorWithName_dynamicProvider(None, &provider) }
}

/// Like [`dynamic`], with `light` as an sRGB constant.
fn adaptive(light: [f64; 3], dark: fn() -> Retained<NSColor>) -> Retained<NSColor> {
    let [red, green, blue] = light;
    dynamic(
        move || NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.0),
        dark,
    )
}

/// Secondary text for 10pt type: `secondaryLabelColor` is about 3:1 there on the light popover,
/// so the light appearance gets `labelColor` at 72% instead. Dark keeps the system colour.
fn small_secondary() -> Retained<NSColor> {
    dynamic(
        || NSColor::labelColor().colorWithAlphaComponent(0.72),
        NSColor::secondaryLabelColor,
    )
}

// The system colours are too pale for text on the light popover, so the light appearance gets
// darker ones. Dark mode keeps the system colours, which read well on it.

/// Orange text: about 5:1 on the light popover.
pub fn warning_text() -> Retained<NSColor> {
    adaptive([0.66, 0.29, 0.0], NSColor::systemOrangeColor)
}

/// Orange for the 28pt headline (#D35F00), where 3:1 is enough.
fn warning_large() -> Retained<NSColor> {
    adaptive(
        [211.0 / 255.0, 95.0 / 255.0, 0.0],
        NSColor::systemOrangeColor,
    )
}

/// Red text: about 5:1 on the light popover.
pub fn critical_text() -> Retained<NSColor> {
    adaptive([0.77, 0.12, 0.08], NSColor::systemRedColor)
}

/// Whether the last [`SUSTAINED_SAMPLES`] samples of system plus user averaged [`SUSTAINED_CPU`].
fn sustained(history: &VecDeque<[f64; 2]>) -> bool {
    let Some(skip) = history.len().checked_sub(SUSTAINED_SAMPLES) else {
        return false;
    };
    let sum: f64 = history.iter().skip(skip).flatten().sum();
    sum / SUSTAINED_SAMPLES as f64 >= SUSTAINED_CPU
}

fn push<const N: usize>(history: &mut VecDeque<[f64; N]>, value: [f64; N]) {
    if history.len() == HISTORY_LEN {
        history.pop_front();
    }
    history.push_back(value);
}

/// Sets an element's label, frame and selection. The frame is in the view's flipped coordinates, but the
/// parent space has its origin at the bottom left, so the y axis is mirrored.
fn place(element: &NSAccessibilityElement, item: &Item) {
    let mut frame = item.frame;
    frame.origin.y = HEIGHT - frame.origin.y - frame.size.height;
    element.setAccessibilityFrameInParentSpace(frame);
    // SAFETY: the setters take an NSString and a BOOL.
    unsafe {
        let _: () = msg_send![element, setAccessibilityLabel: &*NSString::from_str(&item.label)];
        let _: () = msg_send![element, setAccessibilitySelected: Bool::new(item.selected)];
    }
}

fn draw(model: &Model, tab: Tab, efficiency_cores: usize, items: &mut Items) {
    let style = Styles::new();
    let Some(sample) = &model.latest else {
        let size = style.secondary.size("Collecting…");
        let frame = rect(
            (WIDTH - size.width) / 2.0,
            (HEIGHT - size.height) / 2.0,
            size.width,
            size.height,
        );
        style
            .secondary
            .draw("Collecting…", frame.origin.x, frame.origin.y);
        items.add(("collecting", 0), Role::Text, frame, || "Collecting".into());
        return;
    };
    let y = match tab {
        Tab::Cpu => draw_cpu(&style, model, &sample.cpu, efficiency_cores, items),
        Tab::Memory => draw_memory(&style, model, &sample.memory, items),
    };
    debug_assert_eq!(y, ROWS_TOP, "draw_* and the layout constants disagree");
    process_table(&style, model, tab, items);
    separator(HEIGHT - FOOTER + 6.0);
    footer_hint(&style, model, tab);
}

/// The keys that do something now, level with the Quit Wisp button's label, and short enough to
/// stay clear of it (the longest is the first). A selected row says what its keys do, if
/// anything. VoiceOver has the keys' own announcements.
fn footer_hint(style: &Styles, model: &Model, tab: Tab) {
    let selected = model.selected_index(tab).map(|i| &model.rows(tab)[i]);
    let confirming = model
        .rows(tab)
        .iter()
        .any(|r| model.confirming(r.process.pid));
    let hints: &[(&str, &str)] = match selected {
        _ if confirming => &[("⌥", "again to force quit")],
        _ if model.armed_row(tab).is_some() => &[("⌥", "force quit")],
        Some(row) => match model.plain_action(row) {
            Some(PlainAction::Quit) => &[("⌘⌫", "quit"), ("⌥⌘⌫", "force")],
            Some(PlainAction::Show) => &[("⌘⌫", "show"), ("⌥⌘⌫", "force")],
            None if row.can_quit() => &[("⌥⌘⌫", "force quit")],
            None => &[],
        },
        None => &[("↑↓", "select"), ("⌘⌫", "quit process")],
    };
    let y = HEIGHT - PAD - 16.0;
    hints.iter().fold(PAD, |x, (keys, action)| {
        let x = style.hint_key.draw(keys, x, y) + 3.0;
        style.hint.draw(action, x, y) + 10.0
    });
}

/// Draws the CPU tab down to the process rows, and returns where they start.
fn draw_cpu(
    style: &Styles,
    model: &Model,
    cpu: &CpuUsage,
    efficiency_cores: usize,
    items: &mut Items,
) -> f64 {
    let mut y = TOP;
    let percents = cpu.percents();
    let busy = sustained(&model.cpu_history);
    let headline = if busy { &style.big_warning } else { &style.big };
    let suffix = if busy { " · high for 30s" } else { "" };
    let frame = header(style, headline, y, &percent_text(percents.total), suffix);
    items.add(("headline", 0), Role::Text, frame, || {
        let busy = if busy {
            format!(", {SUSTAINED_LABEL}")
        } else {
            String::new()
        };
        format!("CPU {}{busy}", percent_text(percents.total))
    });
    y += HEADER;

    let readings = model.readings;
    // Uptime first: it's always there, so the others appearing never shift it.
    let chips: Vec<Chip> = [
        sys::uptime().map(|u| Chip::new("uptime", format!("Up {}", uptime(u)), &style.chip)),
        readings
            .temperature
            .map(|t| temperature_chip(t, &style.chip)),
        readings
            .frequency
            .map(|mhz| Chip::new("frequency", format!("{:.2} GHz", mhz / 1000.0), &style.chip)),
    ]
    .into_iter()
    .flatten()
    .collect();
    chip_row(&chips, y, items);
    y += CHIPS;

    let colors = Colors::new();
    let frame = rect(PAD, y, INNER, GRAPH - 8.0);
    graph(&model.cpu_history, [&colors.system, &colors.user], frame);
    items.add(("graph", 0), Role::Graph, frame, || {
        graph_summary("CPU", "system and user", &model.cpu_history)
    });
    y += GRAPH;

    let legend = [
        Legend::new(
            "System",
            percent_text(percents.system),
            Some(&colors.system),
        ),
        Legend::new("User", percent_text(percents.user), Some(&colors.user)),
        Legend::new("Idle", percent_text(percents.idle), None),
    ];
    legend_grid(style, &legend, &CPU_LEGEND_SHARES, y - LEGEND_LIFT, items);
    y += LEGEND;

    core_bars(
        style,
        cpu,
        efficiency_cores,
        rect(PAD, y, INNER, CORE_BARS),
        items,
    );
    y += CORES;

    y += LOAD_GAP;
    let [one, five, fifteen] = cpu.load_average;
    // Short, so three pairs fit at any value; VoiceOver gets the full name.
    style.secondary.draw("Load", PAD, y);
    // Each value ends at a legend column's end, with its caption just before it: 1m under the
    // System value, 5m under User's and 15m at the margin. Digits are monospaced, so the pairs
    // only move when a value gains or loses a digit.
    let pair = |name, value, right| {
        let value_x = style.body_mono.draw_right(&load(value), right, y);
        style.secondary.draw_right(name, value_x - 4.0, y);
    };
    pair("1m", one, column_right(&CPU_LEGEND_SHARES, 0));
    pair("5m", five, column_right(&CPU_LEGEND_SHARES, 1));
    pair("15m", fifteen, WIDTH - PAD);
    items.add(("load", 0), Role::Text, rect(PAD, y, INNER, LINE), || {
        format!(
            "Load average: 1 minute {}, 5 minutes {}, 15 minutes {}",
            load(one),
            load(five),
            load(fifteen)
        )
    });
    y += LINE + BREAK;
    separator(y - BREAK / 2.0);
    y + TABLE_HEADER
}

/// Draws the Memory tab down to the process rows, and returns where they start.
fn draw_memory(style: &Styles, model: &Model, memory: &Memory, items: &mut Items) -> f64 {
    let mut y = TOP;
    // The headline is the sum of the legend's rounded parts, and Available is what's left of the
    // total, so the figures on screen add up.
    let used_tenths: u64 = [memory.app, memory.wired, memory.compressed]
        .into_iter()
        .map(gib_tenths)
        .sum();
    let used_bytes = used_tenths as f64 / 10.0 * GIB;
    let (used, total) = (
        format!("{:.1}", used_tenths as f64 / 10.0),
        format!("{:.0}", memory.total as f64 / GIB),
    );
    let share = percent(memory.used() as f64 / memory.total as f64);
    let (name, color, text, big) = match memory.pressure {
        Pressure::Normal => (
            "normal",
            NSColor::systemGreenColor(),
            &style.chip,
            &style.big,
        ),
        Pressure::Warning => (
            "warning",
            NSColor::systemOrangeColor(),
            &style.chip,
            &style.big_warning,
        ),
        Pressure::Critical => (
            "critical",
            NSColor::systemRedColor(),
            &style.chip_alert,
            &style.big_critical,
        ),
    };
    let frame = header(style, big, y, &used, &format!(" / {total} GB · {share}"));
    items.add(("headline", 0), Role::Text, frame, || {
        format!("Memory {used} of {total} GB used, {share}")
    });
    y += HEADER;

    chip_row(
        &[
            Chip::new("pressure", format!("Pressure {name}"), text).with_lead(Lead::Dot(color)),
            Chip::new(
                "swap",
                format!("Swap {}", bytes(memory.swap_used)),
                &style.chip,
            ),
        ],
        y,
        items,
    );
    y += CHIPS;

    let parts = memory_parts(memory);
    let frame = rect(PAD, y, INNER, MEMORY_GRAPH - 8.0);
    graph(
        &model.memory_history,
        parts.each_ref().map(|part| &*part.2),
        frame,
    );
    items.add(("graph", 0), Role::Graph, frame, || {
        graph_summary("Memory", "app, wired and compressed", &model.memory_history)
    });
    y += MEMORY_GRAPH;

    // Rows read in the graph's stack order, top to bottom. Available includes file cache the
    // system gives back on demand, so it isn't "free".
    let [app, wired, compressed] = &parts;
    fn part<'a>(
        &(label, size, ref color): &'a (&'static str, u64, Retained<NSColor>),
    ) -> Legend<'a> {
        Legend::new(label, bytes(size), Some(color))
    }
    let legend = [
        part(compressed),
        part(wired),
        part(app),
        Legend::new(
            "Available",
            bytes((memory.total as f64 - used_bytes).max(0.0) as u64),
            None,
        ),
    ];
    // Compressed is the widest label, so the first column gets the larger share.
    legend_grid(style, &legend, &[11.0, 9.0], y - LEGEND_LIFT, items);
    y += MEMORY_LEGEND_ROWS * LINE + BREAK - LEGEND_LIFT;
    separator(y - BREAK / 2.0);
    y + TABLE_HEADER
}

/// The headline number, with a smaller suffix on its baseline. Returns the frame it covers.
fn header(style: &Styles, value_style: &Style, y: f64, value: &str, suffix: &str) -> NSRect {
    let end = value_style.draw(value, PAD, y);
    let end = style.secondary.draw(suffix, end, y + 15.0);
    rect(PAD, y, end - PAD, HEADER - 4.0)
}

struct Chip<'a> {
    key: &'static str,
    text: String,
    /// What VoiceOver says, when the text alone isn't enough.
    label: Option<String>,
    lead: Option<Lead>,
    style: &'a Style,
}

/// What a chip shows before its text.
enum Lead {
    Dot(Retained<NSColor>),
    Symbol(Retained<NSImage>),
}

impl Lead {
    /// Its width and the gap after it.
    fn width(&self) -> f64 {
        match self {
            Self::Dot(_) => 10.0,
            Self::Symbol(_) => 12.0,
        }
    }

    fn draw(&self, x: f64, y: f64) {
        match self {
            Self::Dot(color) => fill(rect(x, y + 6.0, 6.0, 6.0), color, 3.0),
            Self::Symbol(image) => draw_image(image, rect(x, y + 3.0, 8.0, 12.0), 1.0),
        }
    }
}

impl<'a> Chip<'a> {
    fn new(key: &'static str, text: String, style: &'a Style) -> Self {
        Self {
            key,
            text,
            label: None,
            lead: None,
            style,
        }
    }

    fn with_lead(self, lead: Lead) -> Self {
        Self {
            lead: Some(lead),
            ..self
        }
    }
}

/// The CPU temperature in the locale's unit, with a thermometer in place of a "CPU" prefix.
fn temperature_chip(celsius: f64, style: &Style) -> Chip<'_> {
    let (value, unit) = if NSLocale::currentLocale().usesMetricSystem() {
        (celsius, "C")
    } else {
        (celsius * 9.0 / 5.0 + 32.0, "F")
    };
    let chip = Chip::new("temperature", format!("{value:.0} °{unit}"), style);
    let chip = Chip {
        label: Some(format!("CPU temperature {value:.0} degrees")),
        ..chip
    };
    // SAFETY: AppKit's font-weight statics are initialised before main runs.
    let weight = unsafe { NSFontWeightRegular };
    match symbol(
        ns_string!("thermometer.medium"),
        &hierarchical(&NSColor::secondaryLabelColor()),
        Some((CHIP_SIZE, weight)),
    ) {
        Some(image) => chip.with_lead(Lead::Symbol(image)),
        None => chip,
    }
}

/// Small rounded pills, left to right.
fn chip_row(chips: &[Chip], y: f64, items: &mut Items) {
    let mut x = PAD;
    for chip in chips {
        let lead_width = chip.lead.as_ref().map_or(0.0, Lead::width);
        let width = chip.style.width(&chip.text) + 14.0 + lead_width;
        fill(
            rect(x, y, width, 18.0),
            &NSColor::quaternaryLabelColor(),
            9.0,
        );
        if let Some(lead) = &chip.lead {
            lead.draw(x + 7.0, y);
        }
        chip.style.draw(&chip.text, x + 7.0 + lead_width, y + 2.0);
        items.add((chip.key, 0), Role::Text, rect(x, y, width, 18.0), || {
            chip.label.clone().unwrap_or_else(|| chip.text.clone())
        });
        x += width + 6.0;
    }
}

/// A legend entry. No colour means the swatch is the graph's empty well, outlined.
struct Legend<'a> {
    label: &'static str,
    value: String,
    color: Option<&'a NSColor>,
}

impl<'a> Legend<'a> {
    fn new(label: &'static str, value: String, color: Option<&'a NSColor>) -> Self {
        Self {
            label,
            value,
            color,
        }
    }
}

impl Legend<'_> {
    /// How wide `legend_item` draws it when the value follows the label.
    fn width(&self, style: &Styles) -> f64 {
        13.0 + style.secondary.width(self.label) + 5.0 + style.body_mono.width(&self.value)
    }
}

/// The CPU legend's relative column widths, sized so each fits its label and a value at 100%.
const CPU_LEGEND_SHARES: [f64; 3] = [1.15, 1.0, 0.85];

/// Where a legend column's values end: its right edge, less the gutter before the next column.
fn column_right(shares: &[f64], column: usize) -> f64 {
    let total: f64 = shares.iter().sum();
    let gutter = if column + 1 < shares.len() { 14.0 } else { 0.0 };
    PAD + shares[..=column].iter().sum::<f64>() / total * INNER - gutter
}

/// Entries in columns of the given relative widths, row by row from `y`. Each column starts at a
/// fixed x, so a value changing width never moves its neighbours, and values end at their column's
/// right edge (the margin for the last column).
fn legend_grid(style: &Styles, entries: &[Legend], shares: &[f64], y: f64, items: &mut Items) {
    let total: f64 = shares.iter().sum();
    for (i, item) in entries.iter().enumerate() {
        let column = i % shares.len();
        let x = PAD + shares[..column].iter().sum::<f64>() / total * INNER;
        let right = column_right(shares, column);
        let y = y + (i / shares.len()) as f64 * LINE;
        legend_item(style, item, x, y, Some(right), items);
    }
}

/// Draws a swatch, the label and the value at `x`. The value follows the label, or ends at
/// `value_right` when that's given. Returns where the entry ends.
fn legend_item(
    style: &Styles,
    item: &Legend,
    x: f64,
    y: f64,
    value_right: Option<f64>,
    items: &mut Items,
) -> f64 {
    let swatch = rect(x, y + 4.0, 8.0, 8.0);
    match item.color {
        Some(color) => fill(swatch, &tint(color), 2.0),
        None => {
            fill(swatch, &NSColor::quinaryLabelColor(), 2.0);
            let outline = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                rect(x + 0.5, y + 4.5, 7.0, 7.0),
                1.5,
                1.5,
            );
            NSColor::secondaryLabelColor().setStroke();
            outline.stroke();
        }
    }
    let label_end = style.secondary.draw(item.label, x + 13.0, y);
    let end = match value_right {
        Some(right) => {
            style.body_mono.draw_right(&item.value, right, y);
            right
        }
        None => style.body_mono.draw(&item.value, label_end + 5.0, y),
    };
    items.add(
        (item.label, 0),
        Role::Text,
        rect(x, y, end - x, LINE),
        || format!("{} {}", item.label, item.value),
    );
    end
}

/// How graph bands and core bars are drawn: a soft `area` under a crisp 1pt `edge` along its top.
fn tinted(area: &NSBezierPath, edge: &NSBezierPath, color: &NSColor) {
    tint(color).setFill();
    area.fill();
    color.setStroke();
    edge.setLineWidth(1.0);
    edge.stroke();
}

/// History as stacked areas, newest sample on the right, `layers[0]` at the bottom. Each sample's
/// layers are shares of the same whole, so the scale is fixed from 0 to 100%.
fn graph<const N: usize>(history: &VecDeque<[f64; N]>, colors: [&NSColor; N], frame: NSRect) {
    let (left, top) = (frame.origin.x, frame.origin.y);
    let (width, height) = (frame.size.width, frame.size.height);
    let bottom = top + height;
    fill(frame, &NSColor::quinaryLabelColor(), RADIUS);
    if history.len() < 2 {
        return;
    }

    let step = width / (HISTORY_LEN - 1) as f64;
    let first_x = left + width - step * (history.len() - 1) as f64;
    let x = |i: usize| first_x + step * i as f64;
    // One point shorter, so a 100% sample's 1pt top line stays inside the well.
    let y = |share: f64| bottom - share * (height - 1.0);
    // Where each layer ends in each sample, stacked on the ones below.
    let tops: Vec<[f64; N]> = history
        .iter()
        .map(|layers| {
            let mut sum = 0.0;
            layers.map(|share| {
                sum = (sum + share).clamp(0.0, 1.0);
                sum
            })
        })
        .collect();

    NSGraphicsContext::saveGraphicsState_class();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(frame, RADIUS, RADIUS).addClip();
    for (layer, color) in colors.iter().enumerate() {
        let below = |i: usize| layer.checked_sub(1).map_or(0.0, |lower| tops[i][lower]);
        let edge = NSBezierPath::bezierPath();
        edge.moveToPoint(NSPoint::new(x(0), y(tops[0][layer])));
        for (i, sample) in tops.iter().enumerate().skip(1) {
            edge.lineToPoint(NSPoint::new(x(i), y(sample[layer])));
        }
        let band = NSBezierPath::bezierPath();
        band.appendBezierPath(&edge);
        for i in (0..tops.len()).rev() {
            band.lineToPoint(NSPoint::new(x(i), y(below(i))));
        }
        band.closePath();
        tinted(&band, &edge, color);
    }
    NSGraphicsContext::restoreGraphicsState_class();
}

/// "CPU history, last 2 minutes: system and user, now 43%, peak 71%". Each sample's layers add up
/// to its share of the whole.
fn graph_summary<const N: usize>(name: &str, layers: &str, history: &VecDeque<[f64; N]>) -> String {
    let total = |sample: &[f64; N]| sample.iter().sum::<f64>().min(1.0);
    let now = history.back().map_or(0.0, total);
    let peak = history.iter().map(total).fold(0.0, f64::max);
    format!(
        "{name} history, last 2 minutes: {layers}, now {}, peak {}",
        percent(now),
        percent(peak)
    )
}

/// One bar per core, performance cores first, then efficiency cores, each group captioned like a
/// legend entry with its average load.
fn core_bars(
    style: &Styles,
    cpu: &CpuUsage,
    efficiency_cores: usize,
    frame: NSRect,
    items: &mut Items,
) {
    let (efficiency, performance) = cpu.cores.split_at(efficiency_cores.min(cpu.cores.len()));
    let colors = Colors::new();
    let bars: Vec<_> = performance
        .iter()
        .map(|v| (v, &colors.performance))
        .chain(efficiency.iter().map(|v| (v, &colors.efficiency)))
        .collect();

    let gap = 3.0;
    // The two kinds of core are set apart by a wider gap.
    let extra = if efficiency.is_empty() || performance.is_empty() {
        0.0
    } else {
        6.0 - gap
    };
    let count = cpu.cores.len().max(1) as f64;
    let bar_width = (frame.size.width - gap * (count - 1.0) - extra) / count;
    let bar_x = |i: usize| {
        let efficiency_start = i >= performance.len();
        frame.origin.x + i as f64 * (bar_width + gap) + if efficiency_start { extra } else { 0.0 }
    };
    let track = NSColor::quinaryLabelColor();
    let bottom = frame.origin.y + frame.size.height;
    for (i, &(value, color)) in bars.iter().enumerate() {
        let x = bar_x(i);
        fill(
            rect(x, frame.origin.y, bar_width, frame.size.height),
            &track,
            2.0,
        );
        // Never thinner than 2pt, so an idle core still shows.
        let height = (value * frame.size.height).max(2.0);
        let top = bottom - height;
        let area = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
            rect(x, top, bar_width, height),
            2.0,
            2.0,
        );
        let edge = NSBezierPath::bezierPath();
        edge.moveToPoint(NSPoint::new(x + 2.0, top + 0.5));
        edge.lineToPoint(NSPoint::new(x + bar_width - 2.0, top + 0.5));
        tinted(&area, &edge, color);
    }

    items.add(("cores", 0), Role::Graph, frame, || {
        let order = if efficiency.is_empty() {
            ""
        } else {
            ", performance cores first"
        };
        let loads: Vec<_> = bars.iter().map(|(value, _)| percent(**value)).collect();
        format!(
            "Load per core, {} cores{order}: {}",
            cpu.cores.len(),
            loads.join(", ")
        )
    });
    let (efficiency_load, performance_load) = cpu.by_kind(efficiency_cores);
    let caption_y = bottom + 6.0;
    let name = if efficiency.is_empty() {
        "Cores"
    } else {
        "P-cores"
    };
    let performance_caption =
        Legend::new(name, percent(performance_load), Some(&colors.performance));
    legend_item(
        style,
        &performance_caption,
        frame.origin.x,
        caption_y,
        None,
        items,
    );
    if !efficiency.is_empty() {
        let efficiency = Legend::new(
            "E-cores",
            percent(efficiency_load),
            Some(&colors.efficiency),
        );
        // Under its first bar, unless that would run past the margin.
        let x = bar_x(performance.len())
            .min(frame.origin.x + frame.size.width - efficiency.width(style));
        legend_item(style, &efficiency, x, caption_y, None, items);
    }
}

/// The memory graph and its legend share this list, so they can't disagree.
fn memory_parts(memory: &Memory) -> [(&'static str, u64, Retained<NSColor>); 3] {
    [
        ("App", memory.app, NSColor::systemBlueColor()),
        ("Wired", memory.wired, NSColor::systemGrayColor()),
        (
            "Compressed",
            memory.compressed,
            NSColor::systemPurpleColor(),
        ),
    ]
}

/// What VoiceOver says for a process row: the name, the figure and any state.
fn row_label(model: &Model, tab: Tab, row: &Row) -> String {
    let process = &row.process;
    let figure = match tab {
        Tab::Cpu => format!("{:.1} percent CPU", process.cpu * 100.0),
        Tab::Memory => format!("{} {FOOTPRINT_NOTE}", bytes(process.memory)),
    };
    let state = model
        .quit_state(process.pid)
        .map_or(String::new(), |state| {
            format!(", {}", state.text().trim_end_matches('…').to_lowercase())
        });
    let confirm = if model.confirming(process.pid) {
        ", confirm force quit"
    } else {
        ""
    };
    let exited = if row.exited { ", exited" } else { "" };
    let reason = process.permission.reason().map_or(String::new(), |reason| {
        format!(", can't quit: {}", reason.to_lowercase())
    });
    // Same-named rows are told apart by their pid.
    let twin = model
        .rows(tab)
        .iter()
        .any(|r| r.process.pid != process.pid && r.process.name == process.name);
    let pid = if twin {
        format!(", pid {}", process.pid)
    } else {
        String::new()
    };
    format!(
        "{}{pid}, {figure}{state}{confirm}{exited}{reason}",
        process.name
    )
}

fn process_table(style: &Styles, model: &Model, tab: Tab, items: &mut Items) {
    let header_y = ROWS_TOP - TABLE_HEADER;
    style.label.draw("PROCESS", PAD, header_y);
    let column = match tab {
        Tab::Cpu => "CPU",
        Tab::Memory => "MEMORY",
    };
    style.label.draw_right(column, WIDTH - PAD, header_y);

    if model.rows(tab).is_empty() {
        let text = "No process data";
        let size = style.secondary.size(text);
        let table = TOP_PROCESSES as f64 * ROW;
        let frame = rect(
            (WIDTH - size.width) / 2.0,
            ROWS_TOP + (table - size.height) / 2.0,
            size.width,
            size.height,
        );
        style.secondary.draw(text, frame.origin.x, frame.origin.y);
        items.add(("no-processes", 0), Role::Text, frame, || text.into());
        return;
    }

    for (i, row) in model.rows(tab).iter().enumerate() {
        let y = ROWS_TOP + i as f64 * ROW;
        let process = &row.process;
        let row_frame = rect(PAD - 5.0, y, INNER + 10.0, ROW);
        let state = model.row_state(tab, i);
        items.record(|| Item {
            key: ("row", i),
            role: Role::Process,
            frame: row_frame,
            label: row_label(model, tab, row),
            quit: row.can_quit().then_some(process.pid),
            selected: state.selected,
        });

        let slot = rect(PAD, y + 2.0, 16.0, 16.0);
        let highlighted = state.hovered || state.selected;
        if highlighted {
            let tint = if state.selected {
                NSColor::controlAccentColor().colorWithAlphaComponent(SELECTION_ALPHA)
            } else {
                NSColor::quaternaryLabelColor()
            };
            fill(row_frame, &tint, RADIUS);
        }
        // A ✕ only where there's something to quit; the rest keep their icon.
        let (glyph, fraction) = if highlighted && state.can_quit {
            let (image, fraction) = match (state.armed, state.pressed) {
                (false, _) => (
                    symbol(
                        ns_string!("xmark.circle.fill"),
                        &hierarchical(&NSColor::secondaryLabelColor()),
                        None,
                    ),
                    1.0,
                ),
                (true, pressed) => (
                    symbol(ns_string!("xmark.circle.fill"), &armed_cross(), None),
                    if pressed { 0.6 } else { 1.0 },
                ),
            };
            (image.map(|icon| (icon, slot)), fraction)
        } else {
            // An app's icon fades when it can't be quit; the symbols that stand in for other
            // processes carry that themselves, in a lock, and sit smaller than the slot so they
            // read quieter than an app.
            let fraction = if state.dimmed || (!process.quittable() && row.icon.is_some()) {
                0.4
            } else {
                1.0
            };
            let glyph = match &row.icon {
                Some(icon) => Some((icon.clone(), slot)),
                None => {
                    let name = if process.quittable() {
                        ns_string!("terminal")
                    } else {
                        ns_string!("lock")
                    };
                    symbol(name, &hierarchical(&NSColor::secondaryLabelColor()), None)
                        .map(|icon| (icon, rect(PAD + 2.0, y + 4.0, 12.0, 12.0)))
                }
            };
            (glyph, fraction)
        };
        if let Some((icon, frame)) = glyph {
            draw_image(&icon, frame, fraction);
        }

        let text = row_text(style, tab, row, &state);
        text.value_style
            .draw_right(&text.value, WIDTH - PAD, y + 2.0);
        text.name_style.draw(&text.name, NAME_X, y + 2.0);
    }
}

impl Model {
    /// How the process row at `index` of `tab` is drawn. Its row must exist.
    fn row_state(&self, tab: Tab, index: usize) -> RowState {
        let row = &self.rows(tab)[index];
        let quit_state = self.quit_state(row.process.pid);
        let armed = self.armed_row(tab) == Some(index);
        RowState {
            can_quit: row.can_quit(),
            hovered: self.hover.is_some_and(|h| h.row == index),
            selected: self.selection(tab).pid == Some(row.process.pid),
            armed,
            confirming: self.confirming(row.process.pid),
            pressed: armed
                && self
                    .press
                    .is_some_and(|p| p.target.row == index && p.target.on_quit),
            dimmed: row.exited || quit_state == Some(QuitState::Quitting),
            quit_state,
            plain: self.plain_action(row),
        }
    }
}

/// How a process row is drawn, from the model's pointer, keyboard and quit state.
struct RowState {
    can_quit: bool,
    hovered: bool,
    selected: bool,
    /// The pointer is on a ✕ that would quit.
    armed: bool,
    /// The ✕ is armed and the mouse button is down on it.
    pressed: bool,
    /// Waiting for a second ⌥-press to force quit it.
    confirming: bool,
    /// On its way out, so its name is secondary and its icon fades.
    dimmed: bool,
    quit_state: Option<QuitState>,
    plain: Option<PlainAction>,
}

/// The texts of a process row: the value column and the name, which gives way to it.
struct RowText<'a> {
    value: String,
    value_style: &'a Style,
    name: String,
    name_style: &'a Style,
}

fn row_text<'a>(style: &'a Styles, tab: Tab, row: &Row, state: &RowState) -> RowText<'a> {
    let process = &row.process;
    let option = NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Option);
    // The ✕ offers a quit; a selected row keeps its figure, since the footer has the keys.
    let (value, value_style) = if row.exited {
        ("Exited".to_owned(), &style.secondary)
    } else if state.confirming && (option || !state.armed) {
        // An armed row says what a plain click would do until ⌥ is held again.
        ("Confirm".to_owned(), &style.armed)
    } else if let Some(quit_state) = state.quit_state
        && !(state.armed && option)
    {
        // What a plain click does on a stuck app.
        if state.armed && state.plain == Some(PlainAction::Show) {
            ("Show".to_owned(), &style.warning)
        } else {
            let style = if quit_state == QuitState::Quitting {
                &style.secondary
            } else {
                &style.warning
            };
            (quit_state.text().to_owned(), style)
        }
    } else if let Some(reason) = process
        .permission
        .reason()
        .filter(|_| state.hovered || state.selected)
    {
        (reason.to_owned(), &style.secondary)
    } else if state.armed {
        let label = if option { "Force Quit" } else { "Quit" };
        (label.to_owned(), &style.armed)
    } else {
        let figure = match tab {
            Tab::Cpu => format!("{:.1}%", process.cpu * 100.0),
            Tab::Memory => bytes(process.memory),
        };
        (figure, &style.body_mono)
    };

    // Every row keeps room for a figure, so names don't shift as figures change.
    let widest = match tab {
        Tab::Cpu => "100.0%",
        Tab::Memory => "888.8 MB",
    };
    let figure_width = style.body_mono.width(widest);
    let name_end = (WIDTH - PAD - value_style.width(&value)).min(WIDTH - PAD - figure_width) - 8.0;
    let name_style = if state.dimmed {
        &style.secondary
    } else {
        &style.body
    };
    let name = name_style.truncate_middle(&process.name, name_end - NAME_X);
    RowText {
        value,
        value_style,
        name,
        name_style,
    }
}

const SELECTION_ALPHA: f64 = 0.25;
/// Extra space after each character of the uppercase table headers.
const LABEL_TRACKING: f64 = 0.5;
const CHIP_SIZE: f64 = 11.0;

/// An SF Symbol, at a font's point size and weight if given: the ✕ over a hovered or selected
/// row's icon, the stand-in for processes that aren't apps, and the thermometer.
fn symbol(
    name: &NSString,
    config: &NSImageSymbolConfiguration,
    font: Option<(f64, f64)>,
) -> Option<Retained<NSImage>> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(name, None)?;
    match font {
        Some((size, weight)) => {
            image.imageWithSymbolConfiguration(&config.configurationByApplyingConfiguration(
                &NSImageSymbolConfiguration::configurationWithPointSize_weight(size, weight),
            ))
        }
        None => image.imageWithSymbolConfiguration(config),
    }
}

/// A symbol in one colour, shaded by layer.
fn hierarchical(color: &NSColor) -> Retained<NSImageSymbolConfiguration> {
    NSImageSymbolConfiguration::configurationWithHierarchicalColor(color)
}

/// The armed ✕: a solid red disc with a white cross.
fn armed_cross() -> Retained<NSImageSymbolConfiguration> {
    let (cross, disc) = (NSColor::whiteColor(), NSColor::systemRedColor());
    NSImageSymbolConfiguration::configurationWithPaletteColors(&NSArray::from_slice(&[
        &*cross, &*disc,
    ]))
}

/// Draws `image` as large as fits in `slot` without distorting it, centred.
fn draw_image(image: &NSImage, slot: NSRect, fraction: f64) {
    let natural = image.size();
    let scale = (slot.size.width / natural.width).min(slot.size.height / natural.height);
    let size = NSSize::new(natural.width * scale, natural.height * scale);
    let frame = rect(
        slot.origin.x + (slot.size.width - size.width) / 2.0,
        slot.origin.y + (slot.size.height - size.height) / 2.0,
        size.width,
        size.height,
    );
    // SAFETY: a zero source rect means the whole image, and no hints are passed.
    unsafe {
        image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
            frame,
            NSRect::ZERO,
            NSCompositingOperation::SourceOver,
            fraction,
            true,
            None,
        );
    }
}

fn separator(y: f64) {
    fill(rect(PAD, y, INNER, 1.0), &NSColor::separatorColor(), 0.0);
}

fn fill(frame: NSRect, color: &NSColor, radius: f64) {
    color.setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(frame, radius, radius).fill();
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

/// A load average, to two decimals, or one from 100 on so the line stays inside the margin.
fn load(value: f64) -> String {
    if value >= 100.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    }
}

pub fn percent_text(whole: u32) -> String {
    format!("{whole}%")
}

pub fn percent(fraction: f64) -> String {
    percent_text(cpu::whole_percent(fraction))
}

/// Under 1000 MB in whole megabytes, from 100 GB in whole gigabytes, otherwise gigabytes with one
/// decimal. Used everywhere.
/// `bytes` in tenths of a gigabyte, rounded as `bytes()` displays them.
fn gib_tenths(bytes: u64) -> u64 {
    (bytes as f64 / GIB * 10.0).round() as u64
}

fn bytes(bytes: u64) -> String {
    match bytes as f64 {
        b if b >= 100.0 * GIB => format!("{:.0} GB", b / GIB),
        b if b >= 1000.0 * MIB => format!("{:.1} GB", b / GIB),
        b => format!("{:.0} MB", b / MIB),
    }
}

fn uptime(uptime: Duration) -> String {
    let minutes = uptime.as_secs() / 60;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, _) => format!("{hours}h {minutes}m"),
        _ => format!("{days}d {hours}h"),
    }
}

/// The CPU tab's colours, shared by the graph, core bars and legend.
struct Colors {
    system: Retained<NSColor>,
    user: Retained<NSColor>,
    efficiency: Retained<NSColor>,
    performance: Retained<NSColor>,
}

impl Colors {
    fn new() -> Self {
        Self {
            system: NSColor::systemRedColor(),
            user: NSColor::systemBlueColor(),
            efficiency: NSColor::systemTealColor(),
            performance: NSColor::systemGrayColor(),
        }
    }
}

/// A font and colour, pre-built into the attribute dictionary AppKit's string drawing wants.
pub struct Style(Retained<NSDictionary<NSAttributedStringKey, AnyObject>>);

impl Style {
    pub fn new(font: &NSFont, color: &NSColor) -> Self {
        // SAFETY: AppKit's attribute-name statics are initialised before main runs.
        let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
        let values: [&AnyObject; 2] = [font, color];
        Self(NSDictionary::from_slices(&keys, &values))
    }

    /// Like [`Style::new`], with `kern` extra points after each character.
    fn tracked(font: &NSFont, color: &NSColor, kern: f64) -> Self {
        // SAFETY: as in `new`.
        let keys = unsafe {
            [
                NSFontAttributeName,
                NSForegroundColorAttributeName,
                NSKernAttributeName,
            ]
        };
        let kern = NSNumber::new_f64(kern);
        let values: [&AnyObject; 3] = [font, color, &kern];
        Self(NSDictionary::from_slices(&keys, &values))
    }

    pub fn width(&self, text: &str) -> f64 {
        self.size(text).width
    }

    fn size(&self, text: &str) -> NSSize {
        // SAFETY: the dictionary maps each attribute key to the type AppKit expects for it.
        unsafe { NSString::from_str(text).sizeWithAttributes(Some(&self.0)) }
    }

    /// `text` with this style, for callers that then recolour part of it.
    pub fn attributed(&self, text: &str) -> Retained<NSMutableAttributedString> {
        // SAFETY: as in `width`.
        unsafe {
            NSMutableAttributedString::initWithString_attributes(
                NSMutableAttributedString::alloc(),
                &NSString::from_str(text),
                Some(&self.0),
            )
        }
    }

    /// Draws with the text's top-left at (x, y) and returns where the text ends.
    fn draw(&self, text: &str, x: f64, y: f64) -> f64 {
        let string = NSString::from_str(text);
        // SAFETY: as in `width`.
        unsafe { string.drawAtPoint_withAttributes(NSPoint::new(x, y), Some(&self.0)) };
        x + self.width(text)
    }

    /// Draws with the text ending at `right` and returns where it starts.
    fn draw_right(&self, text: &str, right: f64, y: f64) -> f64 {
        let x = right - self.width(text);
        self.draw(text, x, y);
        x
    }

    /// Shortens from the middle, so a name's start and its "(Renderer)"-style end both survive,
    /// cutting at a space or "(" where there is one.
    fn truncate_middle(&self, text: &str, max_width: f64) -> String {
        if self.width(text) <= max_width {
            return text.to_owned();
        }
        let chars: Vec<char> = text.chars().collect();
        let join = |head: usize, tail: usize| -> String {
            let head = chars[..head].iter().collect::<String>();
            let tail = chars[chars.len() - tail..].iter().collect::<String>();
            format!("{}…{tail}", head.trim_end())
        };
        let fits = |head: usize, tail: usize| self.width(&join(head, tail)) <= max_width;
        // Start from an even split, move the tail's cut to where a word starts, then give the head
        // all the room that frees.
        let Some(even) = (1..chars.len())
            .rev()
            .map(|kept| (kept - kept / 2, kept / 2))
            .find(|&(head, tail)| fits(head, tail))
        else {
            return "…".into();
        };
        let tail = word_tail(&chars, even.1);
        let head = (even.0..chars.len() - tail)
            .rev()
            .find(|&head| fits(head, tail))
            .unwrap_or(even.0);
        join(head, tail)
    }
}

/// Shortens a truncation's kept `tail` characters so the tail starts a word or a "(" group, if
/// one starts inside it.
fn word_tail(chars: &[char], tail: usize) -> usize {
    let start = chars.len() - tail;
    (start..chars.len())
        .find(|&i| i > 0 && (chars[i] == '(' || chars[i - 1] == ' '))
        .map_or(tail, |i| chars.len() - i)
}

struct Styles {
    label: Style,
    big: Style,
    /// The memory headline at warning and critical pressure.
    big_warning: Style,
    big_critical: Style,
    secondary: Style,
    body: Style,
    body_mono: Style,
    chip: Style,
    chip_alert: Style,
    /// "Still running", "Couldn't quit".
    warning: Style,
    /// The footer's keyboard hint: the keys, then what they do.
    hint_key: Style,
    hint: Style,
    /// "Quit" and "Force Quit" on an armed row.
    armed: Style,
}

impl Styles {
    fn new() -> Self {
        // SAFETY: AppKit's font-weight statics are initialised before main runs.
        let (regular, semibold) = unsafe { (NSFontWeightRegular, NSFontWeightSemibold) };
        let (primary, secondary) = (NSColor::labelColor(), NSColor::secondaryLabelColor());
        let body = NSFont::systemFontOfSize_weight(12.0, regular);
        let small_mono = NSFont::monospacedDigitSystemFontOfSize_weight(CHIP_SIZE, regular);
        let big = NSFont::monospacedDigitSystemFontOfSize_weight(28.0, semibold);
        let critical = critical_text();
        let small = small_secondary();
        Self {
            label: Style::tracked(
                &NSFont::systemFontOfSize_weight(10.0, semibold),
                &small,
                LABEL_TRACKING,
            ),
            big: Style::new(&big, &primary),
            big_warning: Style::new(&big, &warning_large()),
            big_critical: Style::new(&big, &critical),
            secondary: Style::new(&body, &secondary),
            body: Style::new(&body, &primary),
            body_mono: Style::new(
                &NSFont::monospacedDigitSystemFontOfSize_weight(12.0, regular),
                &primary,
            ),
            chip: Style::new(&small_mono, &primary),
            chip_alert: Style::new(&small_mono, &critical),
            warning: Style::new(&body, &warning_text()),
            hint_key: Style::new(&NSFont::systemFontOfSize_weight(10.0, semibold), &small),
            hint: Style::new(&NSFont::systemFontOfSize_weight(10.0, regular), &small),
            armed: Style::new(&NSFont::systemFontOfSize_weight(12.0, semibold), &critical),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes_the_same_everywhere() {
        assert_eq!(bytes(0), "0 MB");
        assert_eq!(bytes(999 << 20), "999 MB");
        assert_eq!(bytes(1000 << 20), "1.0 GB");
        assert_eq!(bytes(3 << 29), "1.5 GB");
        assert_eq!(bytes(99 << 30), "99.0 GB");
        assert_eq!(bytes(100 << 30), "100 GB");
        assert_eq!(bytes(128 << 30), "128 GB");
    }

    #[test]
    fn load_average_drops_a_decimal_from_100() {
        assert_eq!(load(3.456), "3.46");
        assert_eq!(load(99.994), "99.99");
        assert_eq!(load(123.45), "123.5");
    }

    #[test]
    fn sustained_needs_half_a_minute_at_90_percent() {
        let busy = |share: f64, samples| VecDeque::from(vec![[share, 0.0]; samples]);
        assert!(sustained(&busy(0.9, SUSTAINED_SAMPLES)));
        assert!(!sustained(&busy(0.9, SUSTAINED_SAMPLES - 1)));
        assert!(!sustained(&busy(0.89, SUSTAINED_SAMPLES)));
    }

    #[test]
    fn truncation_tail_starts_a_word() {
        let name: Vec<char> = "Microsoft Teams WebView Helper (Renderer)"
            .chars()
            .collect();
        assert_eq!(word_tail(&name, 13), "(Renderer)".len());
        assert_eq!(word_tail(&name, 3), 3, "no word starts inside the tail");
    }
}
