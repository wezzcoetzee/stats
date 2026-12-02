//! Wisp: a menu bar CPU and memory monitor. The menu bar shows two numbers; clicking opens a popover
//! with a CPU tab and a Memory tab, each with history, a breakdown and the busiest processes.

mod cpu;
mod memory;
mod processes;
mod sensors;
mod snapshot;
mod sys;
mod view;

use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
    time::{Duration, Instant},
};

use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak},
    runtime::{AnyObject, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSApplicationActivationPolicy, NSColor, NSEvent, NSEventMask,
    NSFont, NSFontWeightRegular, NSForegroundColorAttributeName, NSPopover, NSPopoverBehavior,
    NSPopoverDelegate, NSSegmentedControl, NSStatusBar, NSStatusItem, NSViewController,
};
use objc2_foundation::{
    MainThreadMarker, NSAttributedString, NSNotification, NSObject, NSObjectProtocol, NSRange,
    NSRectEdge, NSString, NSTimer, NSUserDefaults, ns_string,
};

use cpu::CpuSampler;
use memory::Pressure;
use processes::ProcessSampler;
use sensors::SensorSampler;
use view::{
    SUSTAINED_LABEL, Sample, StatsView, Style, TOP_PROCESSES, Tab, critical_text, percent,
    percent_text, pressure_phrase, warning_text,
};

const INTERVAL_SECONDS: f64 = 2.0;
/// An extra sample this soon after launch, so "Collecting…" is rarely seen, and an extra
/// process and sensor refresh this soon after opening, so they don't wait for the next tick.
const EXTRA_TICK_SECONDS: f64 = 0.5;
/// A second refresh this soon after opening: the frequency is an average between two sensor
/// samples, so it only appears with this one.
const FREQUENCY_TICK_SECONDS: f64 = 1.0;
/// A transient popover can close on the status button's mouse-down, so the button's action,
/// which comes on mouse-up, would reopen it. An open request this soon after a close is ignored.
const REOPEN_GUARD: Duration = Duration::from_millis(250);
/// The user default that remembers the last tab.
const TAB_KEY: &str = "tab";

struct Ivars {
    status_item: Retained<NSStatusItem>,
    font: Retained<NSFont>,
    popover: Retained<NSPopover>,
    view: Retained<StatsView>,
    cpu: RefCell<CpuSampler>,
    processes: RefCell<ProcessSampler>,
    sensors: RefCell<SensorSampler>,
    /// Watches for clicks in other apps while the popover is open, to close it.
    click_monitor: RefCell<Option<Retained<AnyObject>>>,
    /// When the popover last began to close.
    closed_at: Cell<Option<Instant>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and Controller doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Controller;

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl NSPopoverDelegate for Controller {
        #[unsafe(method(popoverWillClose:))]
        fn popover_will_close(&self, _notification: &NSNotification) {
            self.ivars().closed_at.set(Some(Instant::now()));
        }

        #[unsafe(method(popoverDidClose:))]
        fn popover_did_close(&self, _notification: &NSNotification) {
            // A close that finishes animating after a quick reopen mustn't strip the new monitor.
            let ivars = self.ivars();
            if !ivars.popover.isShown() {
                self.remove_click_monitor();
                // Temperature and frequency would be stale on the next opening, so drop them and
                // any sample still waiting; uptime and the processes are refreshed on open.
                ivars.sensors.borrow().finish();
                ivars.processes.borrow_mut().discard();
                ivars.view.clear_readings();
                ivars.view.stop_quit_timer();
                if let Some(button) = ivars.status_item.button(self.mtm()) {
                    button.highlight(false);
                }
            }
        }
    }

    impl Controller {
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: &NSTimer) {
            self.refresh();
        }

        /// Soon after opening: the processes and sensors only, so the graphs keep their 2s steps.
        #[unsafe(method(refreshDetails:))]
        fn refresh_details_tick(&self, _timer: &NSTimer) {
            self.refresh_details();
        }

        #[unsafe(method(togglePopover:))]
        fn toggle_popover(&self, _sender: Option<&AnyObject>) {
            self.toggle();
        }

        #[unsafe(method(switchTab:))]
        fn switch_tab(&self, sender: &NSSegmentedControl) {
            let tab = Tab::from_index(sender.selectedSegment());
            NSUserDefaults::standardUserDefaults().setInteger_forKey(tab.index(), &NSString::from_str(TAB_KEY));
            self.show_tab(tab);
        }
    }
);

impl Controller {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let font = menu_bar_font();
        let width = Style::new(&font, &NSColor::labelColor()).width(&title("100%", "100%")) + 12.0;
        let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(width);
        // Remembers where you ⌘-drag the item to, across launches.
        status_item.setAutosaveName(Some(ns_string!("wisp")));

        let view = StatsView::new(mtm, false);
        let controller = NSViewController::new(mtm);
        controller.setView(&view);
        let popover = NSPopover::new(mtm);
        popover.setBehavior(NSPopoverBehavior::Transient);
        popover.setContentViewController(Some(&controller));

        let this = Self::alloc(mtm).set_ivars(Ivars {
            status_item,
            font,
            popover,
            view,
            cpu: RefCell::new(CpuSampler::new()),
            processes: RefCell::default(),
            sensors: RefCell::default(),
            click_monitor: RefCell::default(),
            closed_at: Cell::default(),
        });
        // SAFETY: init is NSObject's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let target: &AnyObject = &this;
        let ivars = this.ivars();

        ivars
            .popover
            .setDelegate(Some(ProtocolObject::from_ref(&*this)));
        // SAFETY: Controller implements switchTab: and lives as long as the app.
        unsafe {
            ivars.view.tabs().setTarget(Some(target));
            ivars.view.tabs().setAction(Some(sel!(switchTab:)));
        }
        let saved =
            NSUserDefaults::standardUserDefaults().integerForKey(&NSString::from_str(TAB_KEY));
        this.show_tab(Tab::from_index(saved));
        let popover = ivars.popover.clone();
        ivars.view.set_on_close(move || {
            // SAFETY: a nil sender is allowed.
            unsafe { popover.performClose(None) };
        });

        let controller = Weak::new(&*this);
        ivars.view.set_on_quit_finished(move || {
            if let Some(controller) = controller.load() {
                controller.refresh_after_quit();
            }
        });

        if let Some(button) = ivars.status_item.button(mtm) {
            button.setAttributedTitle(&status_title(
                &ivars.font,
                &menu_percent("–"),
                &menu_percent("–"),
                false,
                Pressure::Normal,
            ));
            button.setAccessibilityLabel(Some(ns_string!("Wisp")));
            // SAFETY: Controller implements togglePopover: and lives as long as the app.
            unsafe {
                button.setTarget(Some(target));
                button.setAction(Some(sel!(togglePopover:)));
            }
        }

        let timer = schedule(target, sel!(tick:), INTERVAL_SECONDS, true);
        // Let macOS fire us alongside other wakeups instead of on an exact beat.
        timer.setTolerance(INTERVAL_SECONDS * 0.1);
        schedule(target, sel!(tick:), EXTRA_TICK_SECONDS, false);
        this
    }

    fn show_tab(&self, tab: Tab) {
        let ivars = self.ivars();
        ivars.view.set_tab(tab);
        ivars.popover.setContentSize(ivars.view.frame().size);
    }

    fn refresh(&self) {
        let ivars = self.ivars();
        if let (Some(cpu), Some(memory)) = (ivars.cpu.borrow_mut().sample(), memory::sample()) {
            self.show_sample(Sample { cpu, memory });
        }
        // The processes and sensors don't depend on the system sample.
        self.refresh_details();
    }

    fn show_sample(&self, sample: Sample) {
        let ivars = self.ivars();
        let cpu = sample.cpu.percents().total;
        let (pressure, used) = (
            sample.memory.pressure,
            sample.memory.used() as f64 / sample.memory.total as f64,
        );
        ivars.view.record(sample);
        let Some(button) = ivars.status_item.button(self.mtm()) else {
            return;
        };
        let sustained = ivars.view.cpu_sustained();
        button.setAttributedTitle(&status_title(
            &ivars.font,
            &menu_percent(&percent_text(cpu)),
            &menu_percent(&percent(used)),
            sustained,
            pressure,
        ));
        let busy = if sustained {
            format!(", {SUSTAINED_LABEL}")
        } else {
            String::new()
        };
        let pressure =
            pressure_phrase(pressure).map_or(String::new(), |phrase| format!(", {phrase}"));
        button.setAccessibilityLabel(Some(&NSString::from_str(&format!(
            "CPU {cpu} percent{busy}, memory {} percent{pressure}",
            cpu::whole_percent(used),
        ))));
    }

    /// Processes and sensors are the expensive samples, so they only run while it's open.
    fn refresh_details(&self) {
        let ivars = self.ivars();
        let mut processes = ivars.processes.borrow_mut();
        let shown = ivars.popover.isShown();
        if !shown {
            // Nothing is read while closed; a run left over from the opening is reaped unread.
            processes.discard();
            return;
        }
        // Right after opening nothing is in flight: run one and wait (~75ms), so this refresh
        // measures the window since the opening's run. Every regular tick reads the previous one.
        if !processes.is_running() {
            processes.start();
        }
        // Nothing new when the run was too close to the last to measure.
        if let Some(top) = processes.finish(TOP_PROCESSES) {
            ivars.view.set_processes(top);
        }
        processes.start();
        let mut sensors = ivars.sensors.borrow_mut();
        if let Some(readings) = sensors.finish() {
            ivars.view.set_readings(readings);
        }
        sensors.start();
    }

    /// A quit just finished, so the table is a row short. The run in flight started before the
    /// process went and may still list it, so it's reaped and a fresh one is waited for.
    fn refresh_after_quit(&self) {
        let ivars = self.ivars();
        if ivars.popover.isShown() {
            let mut processes = ivars.processes.borrow_mut();
            processes.finish(TOP_PROCESSES);
            processes.start();
        }
        self.refresh_details();
    }

    fn toggle(&self) {
        let ivars = self.ivars();
        let mtm = self.mtm();
        if ivars.popover.isShown() {
            // SAFETY: a nil sender is allowed.
            unsafe { ivars.popover.performClose(None) };
            return;
        }
        if ivars
            .closed_at
            .get()
            .is_some_and(|at| at.elapsed() < REOPEN_GUARD)
        {
            return;
        }
        let Some(button) = ivars.status_item.button(mtm) else {
            return;
        };
        // Whatever the pointer or keys last pointed at belongs to the previous opening.
        ivars.view.reset_interaction();
        // One blocking run so the list is current on open, and the baseline for the next. No
        // overlapped run yet: it would start too close to this one to measure. The details
        // refresh below waits for one instead, then later runs overlap the ticks.
        let mut processes = ivars.processes.borrow_mut();
        processes.start();
        if let Some(top) = processes.finish(TOP_PROCESSES) {
            ivars.view.set_processes(top);
        }
        drop(processes);
        // Readings arrive from the next tick on; until then the view shows the last ones, so
        // don't wait the full interval for it.
        ivars.sensors.borrow_mut().start();
        let target: &AnyObject = self;
        for seconds in [EXTRA_TICK_SECONDS, FREQUENCY_TICK_SECONDS] {
            schedule(target, sel!(refreshDetails:), seconds, false);
        }

        // Becoming active lets a click anywhere else close the popover.
        NSApplication::sharedApplication(mtm).activate();
        ivars.popover.showRelativeToRect_ofView_preferredEdge(
            button.bounds(),
            &button,
            NSRectEdge::MinY,
        );
        button.highlight(true);
        self.close_on_click_elsewhere();
        ivars.view.focus();
    }

    /// A transient popover closes when another window takes a click, but not always: a click on
    /// the desktop or another app's menu bar item can leave it open. A global monitor sees every
    /// click in other apps; it's only installed while the popover is open, so it costs nothing
    /// the rest of the time. `popoverDidClose:` removes it.
    fn close_on_click_elsewhere(&self) {
        let popover = self.ivars().popover.clone();
        let close = RcBlock::new(move |_event: NonNull<NSEvent>| {
            // SAFETY: a nil sender is allowed.
            unsafe { popover.performClose(None) };
        });
        let mask =
            NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;
        self.remove_click_monitor();
        let monitor = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &close);
        self.ivars().click_monitor.replace(monitor);
    }

    fn remove_click_monitor(&self) {
        if let Some(monitor) = self.ivars().click_monitor.take() {
            // SAFETY: `monitor` came from addGlobalMonitorForEventsMatchingMask:handler:.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
    }
}

/// Padded to the width of "100%" with figure spaces, which are as wide as a digit, so the title
/// always fills the width reserved for it and doesn't shift as values change.
fn menu_percent(percent: &str) -> String {
    format!("{percent:\u{2007}>4}")
}

fn title(cpu: &str, memory: &str) -> String {
    format!("CPU {cpu} │ MEM {memory}")
}

/// The menu bar's own size, with digits of equal width so the title doesn't jitter.
fn menu_bar_font() -> Retained<NSFont> {
    NSFont::monospacedDigitSystemFontOfSize_weight(
        NSFont::menuBarFontOfSize(0.0).pointSize(),
        // SAFETY: AppKit's font-weight statics are initialised before main runs.
        unsafe { NSFontWeightRegular },
    )
}

/// The menu bar title, with the CPU value tinted orange while it's been high for a while, and the
/// memory value when pressure isn't normal. The tints are dynamic, so they resolve against the
/// menu bar's own appearance.
fn status_title(
    font: &NSFont,
    cpu: &str,
    memory: &str,
    cpu_sustained: bool,
    pressure: Pressure,
) -> Retained<NSAttributedString> {
    let string = Style::new(font, &NSColor::labelColor()).attributed(&title(cpu, memory));
    let tint = |location: usize, value: &str, color: &NSColor| {
        let range = NSRange::new(location, NSString::from_str(value).length());
        // SAFETY: the colour attribute takes an NSColor, and `range` covers a value in the title.
        unsafe { string.addAttribute_value_range(NSForegroundColorAttributeName, color, range) };
    };
    if cpu_sustained {
        tint("CPU ".len(), cpu, &warning_text());
    }
    let memory_tint = match pressure {
        Pressure::Normal => None,
        Pressure::Warning => Some(warning_text()),
        Pressure::Critical => Some(critical_text()),
    };
    if let Some(color) = memory_tint {
        tint(
            string.length() - NSString::from_str(memory).length(),
            memory,
            &color,
        );
    }
    Retained::into_super(string)
}

fn schedule(target: &AnyObject, action: Sel, seconds: f64, repeats: bool) -> Retained<NSTimer> {
    // SAFETY: Controller implements every action it schedules, each taking the timer. The timer
    // keeps its target alive.
    unsafe {
        NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
            seconds, target, action, None, repeats,
        )
    }
}

fn main() {
    let mtm = MainThreadMarker::new().expect("AppKit must run on the main thread");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, path, rest @ ..] = args.as_slice()
        && flag == "--snapshot"
    {
        let has = |name: &str| rest.iter().any(|arg| arg == name);
        let tab = if has("--memory") {
            Tab::Memory
        } else {
            Tab::Cpu
        };
        snapshot::write(mtm, path, has("--dark"), tab, has("--hover"));
        return;
    }

    let app = NSApplication::sharedApplication(mtm);
    // Menu bar only: no Dock icon and no app menu.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let _controller = Controller::new(mtm);
    app.run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_values_fill_the_width_of_100_percent() {
        assert_eq!(menu_percent("5%"), "\u{2007}\u{2007}5%");
        assert_eq!(menu_percent("61%"), "\u{2007}61%");
        assert_eq!(menu_percent("100%"), "100%");
    }
}
