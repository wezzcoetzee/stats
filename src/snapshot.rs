//! `wisp --snapshot out.png [--dark] [--memory] [--hover]` renders a popover tab to a PNG with live
//! data and exits. Handy for checking the layout and for screenshots, without clicking the menu bar.
//! It fills the graph's history at 4 samples a second, so it takes about 15s, and reads processes
//! twice a second apart near the end, so their CPU is measured like in the app, not `ps`'s
//! minute-long average. `--hover` shows the first process you can quit with the pointer on its ✕,
//! armed and reading "Quit".

use std::{thread, time::Duration};

use objc2::MainThreadOnly;
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSBackingStoreType, NSBitmapImageFileType, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSDictionary, NSString};

use crate::{
    cpu::CpuSampler,
    memory,
    processes::ProcessSampler,
    sensors::Sensors,
    view::{HISTORY_LEN, Sample, StatsView, TOP_PROCESSES, Tab},
};

/// The sample the processes' baseline run is taken after, 4 samples (1s) before the end.
const BASELINE_AT: usize = HISTORY_LEN - 5;

pub fn write(mtm: MainThreadMarker, path: &str, dark: bool, tab: Tab, hover: bool) {
    let view = StatsView::new(mtm, true);
    view.set_tab(tab);
    // SAFETY: AppKit's appearance-name statics are initialised before main runs.
    let name = unsafe {
        if dark {
            NSAppearanceNameDarkAqua
        } else {
            NSAppearanceNameAqua
        }
    };
    view.setAppearance(NSAppearance::appearanceNamed(name).as_deref());

    let mut cpu = CpuSampler::new();
    let mut processes = ProcessSampler::default();
    let mut sensors = Sensors::new();
    sensors.sample();
    for i in 0..HISTORY_LEN {
        thread::sleep(Duration::from_millis(250));
        if let (Some(cpu), Some(memory)) = (cpu.sample(), memory::sample()) {
            view.record(Sample { cpu, memory });
        }
        if i == BASELINE_AT {
            processes.start();
            processes.finish(TOP_PROCESSES);
        }
    }
    processes.start();
    view.set_processes(processes.finish(TOP_PROCESSES).unwrap_or_default());
    view.set_readings(sensors.sample());
    if hover {
        view.hover_first_quit();
    }

    // An offscreen window gives the view a Retina backing scale.
    // SAFETY: the window is released when it goes out of scope; it's never shown.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            view.frame(),
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: we keep our own reference to the window, so AppKit mustn't release it on close.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setContentView(Some(&view));

    let bounds = view.bounds();
    let bitmap = view
        .bitmapImageRepForCachingDisplayInRect(bounds)
        .expect("bitmap for view");
    view.cacheDisplayInRect_toBitmapImageRep(bounds, &bitmap);
    // SAFETY: an empty properties dictionary is valid for PNG.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .expect("PNG encoding");
    assert!(
        png.writeToFile_atomically(&NSString::from_str(path), true),
        "write {path}"
    );
}
