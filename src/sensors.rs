//! CPU die temperature and average CPU frequency on Apple Silicon.
//!
//! Both are private APIs, reached through plain `extern "C"` bindings so no crate is needed:
//!
//! - Temperature: the `PMU tdie*` sensors (one per core) of the IOHID event system, which needs
//!   no root. The matching services are found once and kept.
//! - Frequency: IOReport's "CPU Core Performance States" residencies, i.e. how long each core
//!   spent in each DVFS state. Weighting the state frequencies, which come from the `pmgr`
//!   device in the IORegistry, by the time spent in each gives the average. Idle time is
//!   excluded.
//!
//! Everything expensive happens in [`Sensors::new`]. A sensor that can't be set up reads `None`.

use std::{
    ffi::{CStr, c_char, c_void},
    ptr::{self, NonNull},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// A baseline older than this is dropped, so reopening the popover doesn't show an average over
/// everything since it was last open.
const STALE_AFTER: Duration = Duration::from_secs(5);

pub struct Sensors {
    temperature: Option<Temperature>,
    frequency: Option<FrequencyReader>,
}

#[derive(Clone, Copy, Default)]
pub struct Readings {
    /// CPU die temperature in °C (average of the CPU core sensors).
    pub temperature: Option<f64>,
    /// Average CPU frequency in MHz since the previous sample, over every core.
    pub frequency: Option<f64>,
}

impl Sensors {
    /// Never panics. If a sensor can't be set up, its reading is just always None.
    pub fn new() -> Self {
        Self {
            temperature: Temperature::new(),
            frequency: FrequencyReader::new(),
        }
    }

    /// Temperature right now, and the average frequency since the previous call
    /// (None on the first call or if unavailable). Called every ~2s, only while the popover is open.
    pub fn sample(&mut self) -> Readings {
        Readings {
            temperature: self.temperature.as_ref().and_then(Temperature::read),
            frequency: self.frequency.as_mut().and_then(FrequencyReader::sample),
        }
    }
}

/// Runs [`Sensors`] on its own thread, because a sample waits ~11ms on the HID sensor reads and
/// the main thread shouldn't. Like `ProcessSampler`, `start` asks for a sample and the next
/// `finish` collects it. The thread (and the ~65ms sensor setup) only starts on the first request,
/// so it costs nothing if the popover is never opened, and it sleeps on the channel in between.
#[derive(Default)]
pub struct SensorSampler {
    worker: Option<(mpsc::Sender<()>, mpsc::Receiver<Readings>)>,
}

impl SensorSampler {
    pub fn start(&mut self) {
        let (requests, _) = self.worker.get_or_insert_with(|| {
            let (request_tx, request_rx) = mpsc::channel();
            let (reading_tx, reading_rx) = mpsc::channel();
            // The sensors hold CF objects that aren't Send, so they're made on the thread itself.
            thread::spawn(move || {
                let mut sensors = Sensors::new();
                for () in request_rx {
                    if reading_tx.send(sensors.sample()).is_err() {
                        break;
                    }
                }
            });
            (request_tx, reading_rx)
        });
        // Only fails if the thread died, and then there's nothing to do but go without.
        let _ = requests.send(());
    }

    /// The newest reading that has finished since the last call, if any.
    pub fn finish(&self) -> Option<Readings> {
        self.worker.as_ref()?.1.try_iter().last()
    }
}

// MARK: Temperature

/// Product name prefix of the per-core die sensors. They carry no CPU-specific name, but there is
/// one per core (14 on an M4 Pro) and nothing else reports as `PMU tdie`.
const DIE_SENSOR: &str = "PMU tdie";
/// `kIOHIDEventTypeTemperature`; its float field is `type << 16`.
const HID_EVENT_TEMPERATURE: i64 = 15;
/// Readings outside this range are sentinels for a sensor that isn't live (`-9200` and the like).
const PLAUSIBLE_CELSIUS: std::ops::Range<f64> = 0.0..150.0;

struct Temperature {
    services: Cf,
    /// Indexes into `services` of the die sensors.
    die: Vec<isize>,
    /// The services belong to the client, so it has to outlive them: fields drop in order.
    _client: Cf,
}

impl Temperature {
    fn new() -> Option<Self> {
        // Usage page 0xff00 / usage 5 is Apple's vendor temperature sensor class.
        let matching = cf_dictionary(
            [c"PrimaryUsagePage", c"PrimaryUsage"],
            [cf_i32(0xff00)?, cf_i32(5)?],
        )?;
        // SAFETY: a null allocator means the default one.
        let client = Cf::new(unsafe { IOHIDEventSystemClientCreate(ptr::null()) })?;
        // SAFETY: both arguments are live objects of the right type.
        unsafe { IOHIDEventSystemClientSetMatching(client.as_ptr(), matching.as_ptr()) };
        // SAFETY: as above; the result follows the create rule.
        let services = Cf::new(unsafe { IOHIDEventSystemClientCopyServices(client.as_ptr()) })?;
        let product = cf_string(c"Product")?;

        // Each sensor shows up as three services with the same name, so keep the first of each.
        let mut seen: Vec<String> = Vec::new();
        let die: Vec<isize> = (0..array_len(&services))
            .filter(|&i| {
                let service = array_item(&services, i);
                // SAFETY: `service` is a service client of the live array; `product` is a CFString.
                let name =
                    Cf::new(unsafe { IOHIDServiceClientCopyProperty(service, product.as_ptr()) });
                let name = name.and_then(|name| name.string());
                match name {
                    Some(name) if name.starts_with(DIE_SENSOR) && !seen.contains(&name) => {
                        seen.push(name);
                        true
                    }
                    _ => false,
                }
            })
            .collect();

        let temperature = Self {
            _client: client,
            services,
            die,
        };
        temperature.read().map(|_| temperature)
    }

    /// Average of the live die sensors.
    fn read(&self) -> Option<f64> {
        let (sum, count) = self
            .die
            .iter()
            .filter_map(|&i| self.celsius(array_item(&self.services, i)))
            .fold((0.0, 0u32), |(sum, count), celsius| {
                (sum + celsius, count + 1)
            });
        (count > 0).then(|| sum / f64::from(count))
    }

    fn celsius(&self, service: CfRef) -> Option<f64> {
        // SAFETY: `service` comes from the live `services` array.
        let event =
            Cf::new(unsafe { IOHIDServiceClientCopyEvent(service, HID_EVENT_TEMPERATURE, 0, 0) })?;
        // SAFETY: `event` is a temperature event, which has this float field.
        let celsius = unsafe {
            IOHIDEventGetFloatValue(event.as_ptr(), (HID_EVENT_TEMPERATURE << 16) as i32)
        };
        PLAUSIBLE_CELSIUS.contains(&celsius).then_some(celsius)
    }
}

// MARK: Frequency

/// IORegistry keys of the DVFS tables of the efficiency and performance clusters on M1 to M4.
/// M5 and later describe theirs in `acc-clusters` instead, which isn't read: no frequency there.
const TABLE_KEYS: [&CStr; 2] = [c"voltage-states1-sram", c"voltage-states5-sram"];

#[derive(Clone, Copy)]
enum Tier {
    Efficiency = 0,
    Performance = 1,
}

/// Per cluster: the frequency in MHz of each active state, lowest first.
struct ClusterTable {
    mhz: Vec<f64>,
    cores: u32,
}

/// One core's channel in the IOReport sample.
struct CoreChannel {
    id: u64,
    tier: Option<Tier>,
    /// Number of leading `IDLE` / `DOWN` / `OFF` states, which are not frequencies.
    inactive: i32,
    /// This core's slice of the residency buffers: one entry per frequency in its table.
    residencies: std::ops::Range<usize>,
}

struct FrequencyReader {
    subscription: Cf,
    channels: Cf,
    channels_key: Cf,
    tables: [ClusterTable; 2],
    cores: Vec<CoreChannel>,
    /// Cumulative residencies at the previous sample, and scratch space for the new one.
    baseline: Vec<i64>,
    latest: Vec<i64>,
    baseline_at: Option<Instant>,
}

impl FrequencyReader {
    fn new() -> Option<Self> {
        let [efficiency, performance] = TABLE_KEYS.map(read_frequency_table);

        let group = cf_string(c"CPU Stats")?;
        let subgroup = cf_string(c"CPU Core Performance States")?;
        // SAFETY: both strings are live; the result follows the create rule.
        let wanted = Cf::new(unsafe {
            IOReportCopyChannelsInGroup(group.as_ptr(), subgroup.as_ptr(), 0, 0, 0)
        })?;
        let mut subscribed = ptr::null();
        // SAFETY: `wanted` is a channel dictionary and `subscribed` a valid out-pointer.
        let subscription = Cf::new(unsafe {
            IOReportCreateSubscription(
                ptr::null(),
                wanted.as_ptr(),
                &mut subscribed,
                0,
                ptr::null(),
            )
        })?;
        let channels = Cf::new(subscribed)?;

        let mut reader = Self {
            subscription,
            channels,
            channels_key: cf_string(c"IOReportChannels")?,
            tables: [
                ClusterTable {
                    mhz: efficiency?,
                    cores: 0,
                },
                ClusterTable {
                    mhz: performance?,
                    cores: 0,
                },
            ],
            cores: Vec::new(),
            baseline: Vec::new(),
            latest: Vec::new(),
            baseline_at: None,
        };
        reader.discover_cores()?;
        Some(reader)
    }

    /// Classifies the sampled channels and sizes the buffers, from one sample's names and states.
    fn discover_cores(&mut self) -> Option<()> {
        let sample = self.create_sample()?;
        let items = self.channel_items(&sample)?;
        let mut total = 0;
        for i in 0..array_len(&items) {
            let item = array_item(&items, i);
            // SAFETY: `item` is a channel dictionary of the live sample.
            let (id, name, states) = unsafe {
                (
                    IOReportChannelGetChannelID(item),
                    string_of(IOReportChannelGetChannelName(item)),
                    IOReportStateGetCount(item),
                )
            };
            let tier = match name.as_deref() {
                Some(name) if name.contains("ECPU") => Some(Tier::Efficiency),
                Some(name) if name.contains("PCPU") => Some(Tier::Performance),
                _ => None,
            };
            // SAFETY: indexes below `states` are in range.
            let inactive = (0..states)
                .take_while(|&s| {
                    let state = unsafe { string_of(IOReportStateGetNameForIndex(item, s)) };
                    matches!(state.as_deref(), Some("IDLE" | "DOWN" | "OFF"))
                })
                .count() as i32;

            // The table must be covered by the core's states, or the two don't describe the same
            // thing and the core is left out.
            let tier = tier.filter(|&tier| {
                self.tables[tier as usize].mhz.len() <= (states - inactive).max(0) as usize
            });
            let width = tier.map_or(0, |tier| self.tables[tier as usize].mhz.len());
            if let Some(tier) = tier {
                self.tables[tier as usize].cores += 1;
            }
            self.cores.push(CoreChannel {
                id,
                tier,
                inactive,
                residencies: total..total + width,
            });
            total += width;
        }
        self.baseline = vec![0; total];
        self.latest = vec![0; total];
        self.tables
            .iter()
            .all(|table| table.cores > 0)
            .then_some(())
    }

    fn create_sample(&self) -> Option<Cf> {
        // SAFETY: both are live objects from the subscription; the result follows the create rule.
        Cf::new(unsafe {
            IOReportCreateSamples(
                self.subscription.as_ptr(),
                self.channels.as_ptr(),
                ptr::null(),
            )
        })
    }

    /// The channel array inside a sample. Borrowed from `sample`, hence the retained copy.
    fn channel_items(&self, sample: &Cf) -> Option<Cf> {
        // SAFETY: `sample` is a dictionary and the key a CFString; the value is borrowed.
        let items = unsafe { CFDictionaryGetValue(sample.as_ptr(), self.channels_key.as_ptr()) };
        Cf::retain(items)
    }

    /// Fills `out` with the cumulative time each core has spent in each frequency state.
    fn read_residencies(&self, out: &mut [i64]) -> Option<()> {
        let sample = self.create_sample()?;
        let items = self.channel_items(&sample)?;
        if array_len(&items) != self.cores.len() as isize {
            return None;
        }
        for (i, core) in self.cores.iter().enumerate() {
            let item = array_item(&items, i as isize);
            // SAFETY: `item` is a channel dictionary of the live sample.
            if unsafe { IOReportChannelGetChannelID(item) } != core.id {
                return None;
            }
            for (state, slot) in out[core.residencies.clone()].iter_mut().enumerate() {
                // SAFETY: the state index is below the count checked in `discover_cores`.
                *slot = unsafe { IOReportStateGetResidency(item, core.inactive + state as i32) };
            }
        }
        Some(())
    }

    /// Average frequency since the previous call.
    fn sample(&mut self) -> Option<f64> {
        let mut latest = std::mem::take(&mut self.latest);
        let read = self.read_residencies(&mut latest);
        let now = Instant::now();
        let previous_at = if read.is_some() {
            self.baseline_at.replace(now)
        } else {
            self.baseline_at.take()
        };
        let fresh = previous_at.is_some_and(|at| now.duration_since(at) <= STALE_AFTER);
        let frequency = (read.is_some() && fresh).then(|| self.average(&self.baseline, &latest));
        if read.is_some() {
            std::mem::swap(&mut self.baseline, &mut latest);
        }
        self.latest = latest;
        frequency
    }

    /// Residency-weighted average per cluster over every core in it, then over both clusters by
    /// core count, in MHz. A cluster that did no work reads as its lowest state.
    fn average(&self, before: &[i64], after: &[i64]) -> f64 {
        let mut weighted = [0.0; 2];
        let mut time = [0.0; 2];
        for core in &self.cores {
            let Some(tier) = core.tier else { continue };
            let table = &self.tables[tier as usize].mhz;
            let range = core.residencies.clone();
            for ((&mhz, &after), &before) in
                table.iter().zip(&after[range.clone()]).zip(&before[range])
            {
                let spent = (after - before).max(0) as f64;
                weighted[tier as usize] += spent * mhz;
                time[tier as usize] += spent;
            }
        }
        let [efficiency, performance] = std::array::from_fn(|t| {
            if time[t] > 0.0 {
                weighted[t] / time[t]
            } else {
                self.tables[t].mhz[0]
            }
        });
        let [e_cores, p_cores] = self.tables.each_ref().map(|table| f64::from(table.cores));
        (efficiency * e_cores + performance * p_cores) / (e_cores + p_cores)
    }
}

/// The frequencies in MHz of one `voltage-states*-sram` DVFS table of the `pmgr` device.
///
/// The table is a list of little-endian `(frequency, voltage)` `u32` pairs. M1 to M3 store Hz and
/// M4 stores kHz; no chip has a state above 100 GHz or below 100 MHz, so the magnitude tells.
fn read_frequency_table(key: &CStr) -> Option<Vec<f64>> {
    let pmgr = find_pmgr()?;
    let key = cf_string(key)?;
    // SAFETY: `pmgr` is a live registry entry and `key` a CFString; the result follows the create rule.
    let data =
        Cf::new(unsafe { IORegistryEntryCreateCFProperty(pmgr.0, key.as_ptr(), ptr::null(), 0) })?;
    // SAFETY: the property is CFData, and the pointer is valid for its length while `data` lives.
    let bytes = unsafe {
        let len = usize::try_from(CFDataGetLength(data.as_ptr())).ok()?;
        std::slice::from_raw_parts(CFDataGetBytePtr(data.as_ptr()), len)
    };
    let raw: Vec<u32> = bytes
        .chunks_exact(8)
        .map(|pair| u32::from_le_bytes([pair[0], pair[1], pair[2], pair[3]]))
        .collect();
    let divisor = if raw.iter().any(|&f| f >= 100_000_000) {
        1e6
    } else {
        1e3
    };
    (!raw.is_empty()).then(|| raw.into_iter().map(|f| f64::from(f) / divisor).collect())
}

/// The IORegistry device holding the DVFS tables: `pmgr` up to M5, `pmgr-child` after.
fn find_pmgr() -> Option<IoObject> {
    let mut iterator = 0;
    // SAFETY: the matching dictionary is consumed by the call; `iterator` is a valid out-pointer.
    let status = unsafe {
        IOServiceGetMatchingServices(
            0,
            IOServiceMatching(c"AppleARMIODevice".as_ptr()),
            &mut iterator,
        )
    };
    let iterator = IoObject(iterator);
    if status != 0 {
        return None;
    }
    loop {
        // SAFETY: `iterator` is a live iterator.
        let entry = IoObject(unsafe { IOIteratorNext(iterator.0) });
        if entry.0 == 0 {
            return None;
        }
        let mut name: [c_char; 128] = [0; 128];
        // SAFETY: `name` is an `io_name_t`, 128 bytes.
        let named = unsafe { IORegistryEntryGetName(entry.0, name.as_mut_ptr()) } == 0;
        // SAFETY: on success the kernel wrote a NUL-terminated name.
        if named
            && matches!(
                unsafe { CStr::from_ptr(name.as_ptr()) }.to_bytes(),
                b"pmgr" | b"pmgr-child"
            )
        {
            return Some(entry);
        }
    }
}

// MARK: CoreFoundation helpers

type CfRef = *const c_void;
const UTF8: u32 = 0x0800_0100;
const SINT32: isize = 3;

/// An owned CoreFoundation object, released on drop.
struct Cf(NonNull<c_void>);

impl Cf {
    /// Takes ownership of a `Create` / `Copy` result; `None` if it is null.
    fn new(object: CfRef) -> Option<Self> {
        NonNull::new(object.cast_mut()).map(Self)
    }

    /// Takes an extra reference to a borrowed object.
    fn retain(object: CfRef) -> Option<Self> {
        let object = NonNull::new(object.cast_mut())?;
        // SAFETY: `object` is a live CF object; CFRetain returns the same pointer.
        Self::new(unsafe { CFRetain(object.as_ptr()) })
    }

    fn as_ptr(&self) -> CfRef {
        self.0.as_ptr()
    }

    fn string(&self) -> Option<String> {
        string_of(self.as_ptr())
    }
}

impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: we own one reference to the object.
        unsafe { CFRelease(self.as_ptr()) };
    }
}

/// An owned IOKit object (registry entry or iterator).
struct IoObject(u32);

impl Drop for IoObject {
    fn drop(&mut self) {
        // SAFETY: releasing 0 is a harmless error, anything else is an object we own.
        unsafe { IOObjectRelease(self.0) };
    }
}

fn cf_string(text: &CStr) -> Option<Cf> {
    // SAFETY: `text` is NUL-terminated; a null allocator means the default one.
    Cf::new(unsafe { CFStringCreateWithCString(ptr::null(), text.as_ptr(), UTF8) })
}

fn cf_i32(value: i32) -> Option<Cf> {
    // SAFETY: `value` is a 32-bit integer, as the type argument says.
    Cf::new(unsafe { CFNumberCreate(ptr::null(), SINT32, ptr::from_ref(&value).cast()) })
}

fn cf_dictionary<const N: usize>(keys: [&CStr; N], values: [Cf; N]) -> Option<Cf> {
    let keys: Vec<Cf> = keys.into_iter().map(cf_string).collect::<Option<_>>()?;
    let keys: [CfRef; N] = std::array::from_fn(|i| keys[i].as_ptr());
    let values: [CfRef; N] = std::array::from_fn(|i| values[i].as_ptr());
    // SAFETY: the arrays hold `N` live objects each and the standard callbacks retain them.
    Cf::new(unsafe {
        CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            N as isize,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        )
    })
}

fn array_len(array: &Cf) -> isize {
    // SAFETY: `array` is a CFArray.
    unsafe { CFArrayGetCount(array.as_ptr()) }
}

/// A borrowed element; valid while the array is.
fn array_item(array: &Cf, index: isize) -> CfRef {
    // SAFETY: `array` is a CFArray and callers stay below its length.
    unsafe { CFArrayGetValueAtIndex(array.as_ptr(), index) }
}

/// A CFString (null allowed) as a Rust string. Names here are short, so one stack buffer suffices.
fn string_of(string: CfRef) -> Option<String> {
    if string.is_null() {
        return None;
    }
    let mut buffer: [c_char; 128] = [0; 128];
    // SAFETY: `string` is a CFString and the buffer length is passed along.
    let copied =
        unsafe { CFStringGetCString(string, buffer.as_mut_ptr(), buffer.len() as isize, UTF8) };
    // SAFETY: on success the buffer holds a NUL-terminated string.
    (copied != 0).then(|| {
        unsafe { CStr::from_ptr(buffer.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    })
}

// MARK: Bindings

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;

    fn CFRetain(object: CfRef) -> CfRef;
    fn CFRelease(object: CfRef);
    fn CFStringCreateWithCString(allocator: CfRef, text: *const c_char, encoding: u32) -> CfRef;
    fn CFStringGetCString(string: CfRef, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFNumberCreate(allocator: CfRef, kind: isize, value: *const c_void) -> CfRef;
    fn CFDictionaryCreate(
        allocator: CfRef,
        keys: *const CfRef,
        values: *const CfRef,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CfRef;
    fn CFDictionaryGetValue(dictionary: CfRef, key: CfRef) -> CfRef;
    fn CFArrayGetCount(array: CfRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CfRef, index: isize) -> CfRef;
    fn CFDataGetLength(data: CfRef) -> isize;
    fn CFDataGetBytePtr(data: CfRef) -> *const u8;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CfRef;
    fn IOServiceGetMatchingServices(main_port: u32, matching: CfRef, iterator: *mut u32) -> i32;
    fn IOIteratorNext(iterator: u32) -> u32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IORegistryEntryGetName(entry: u32, name: *mut c_char) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: CfRef,
        allocator: CfRef,
        options: u32,
    ) -> CfRef;

    fn IOHIDEventSystemClientCreate(allocator: CfRef) -> CfRef;
    fn IOHIDEventSystemClientSetMatching(client: CfRef, matching: CfRef) -> i32;
    fn IOHIDEventSystemClientCopyServices(client: CfRef) -> CfRef;
    fn IOHIDServiceClientCopyProperty(service: CfRef, key: CfRef) -> CfRef;
    fn IOHIDServiceClientCopyEvent(
        service: CfRef,
        kind: i64,
        options: i32,
        timestamp: i64,
    ) -> CfRef;
    fn IOHIDEventGetFloatValue(event: CfRef, field: i32) -> f64;
}

#[link(name = "IOReport")]
unsafe extern "C" {
    fn IOReportCopyChannelsInGroup(group: CfRef, subgroup: CfRef, a: u64, b: u64, c: u64) -> CfRef;
    fn IOReportCreateSubscription(
        allocator: CfRef,
        desired: CfRef,
        subscribed: *mut CfRef,
        flags: u64,
        options: CfRef,
    ) -> CfRef;
    fn IOReportCreateSamples(subscription: CfRef, subscribed: CfRef, options: CfRef) -> CfRef;
    fn IOReportChannelGetChannelID(channel: CfRef) -> u64;
    fn IOReportChannelGetChannelName(channel: CfRef) -> CfRef;
    fn IOReportStateGetCount(channel: CfRef) -> i32;
    fn IOReportStateGetNameForIndex(channel: CfRef, index: i32) -> CfRef;
    fn IOReportStateGetResidency(channel: CfRef, index: i32) -> i64;
}
