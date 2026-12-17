//! Summary of a capture (minidump) of a game that crashed or stopped responding: the
//! modules of the first calls of its main thread and of its busiest threads, with the
//! nearest exported function when it is known, and the exception of a crash.
//!
//! The capture is read without the symbols of the game: the calls are found by scanning
//! the stack for return addresses inside the loaded modules (checked against the call
//! instruction that precedes them when the module file can be read), and named by the
//! exports of the module files. Only this summary is kept, never the capture itself.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use minidump::{
    Minidump, MinidumpException, MinidumpMiscInfo, MinidumpModuleList, MinidumpSystemInfo,
    MinidumpThreadInfoList, MinidumpThreadList, Module, UnifiedMemory,
};
use serde::{Deserialize, Serialize};

use crate::registry::glob_match;

/// The embedded module categories and services.
pub const DIAGNOSTIC_TOML: &str = include_str!("../diagnostic-modules.toml");

/// Calls kept for a thread.
pub const MAX_FRAMES: usize = 8;
/// Busiest threads summarized besides the main one.
pub const BUSY_THREADS: usize = 5;
/// Stack slots examined for return addresses.
const MAX_STACK_SLOTS: u64 = 16_384;
/// An exported function further than this from an address does not name it.
const MAX_EXPORT_DISTANCE: u64 = 0x4000;
/// Largest module file read to name the functions.
const MAX_MODULE_FILE: u64 = 256 * 1024 * 1024;
/// `IMAGE_SCN_MEM_EXECUTE`.
const EXECUTABLE_SECTION: u32 = 0x2000_0000;

/// A call of a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    /// File name of the module (`ws2_32.dll`).
    pub module: String,
    /// Nearest exported function, when known (`connect`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
}

impl Frame {
    /// `module!function` without the extension, lower case, as in the category lists.
    fn key(&self) -> String {
        let stem = module_stem(&self.module);
        match &self.function {
            Some(function) => format!("{stem}!{}", function.to_lowercase()),
            None => stem,
        }
    }
}

/// A summarized thread of the capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub id: u32,
    /// The oldest thread of the program.
    pub main: bool,
    /// Processor time used (user and kernel), in milliseconds.
    pub cpu_ms: u64,
    /// First calls, from the top of the stack.
    pub frames: Vec<Frame>,
    /// Category of the first calls (`network`, `graphics`…), when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

/// Exception being handled when the capture was written (crash).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExceptionSummary {
    pub code: u32,
    /// Where it happened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
}

/// What a capture shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureContent {
    pub threads: Vec<ThreadSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exception: Option<ExceptionSummary>,
}

/// Module and function patterns (`ws2_32`, `kernelbase!waitfor*`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Calls {
    #[serde(default)]
    pub modules: Vec<String>,
    #[serde(default)]
    pub functions: Vec<String>,
}

impl Calls {
    /// Whether a call matches one of the patterns.
    pub fn matches(&self, frame: &Frame) -> bool {
        let stem = module_stem(&frame.module);
        let key = frame.key();
        self.modules
            .iter()
            .any(|pattern| glob_match(pattern, &stem))
            || self
                .functions
                .iter()
                .any(|pattern| glob_match(pattern, &key))
    }
}

/// A category of modules or functions.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub id: String,
    #[serde(default)]
    pub modules: Vec<String>,
    #[serde(default)]
    pub functions: Vec<String>,
    /// Used only when nothing else is found.
    #[serde(default)]
    pub fallback: bool,
    /// Module lists found in this order among the first `within` significant calls.
    #[serde(default)]
    pub sequence: Vec<Vec<String>>,
    #[serde(default)]
    pub within: Option<usize>,
}

impl Category {
    fn module_matches(&self, frame: &Frame) -> bool {
        let stem = module_stem(&frame.module);
        self.modules
            .iter()
            .any(|pattern| glob_match(pattern, &stem))
    }

    fn function_matches(&self, frame: &Frame) -> bool {
        let key = frame.key();
        self.functions
            .iter()
            .any(|pattern| glob_match(pattern, &key))
    }

    /// Whether a call belongs to the category (for a sequence, to its last module list).
    pub fn matches(&self, frame: &Frame) -> bool {
        match self.sequence.last() {
            Some(last) => {
                let stem = module_stem(&frame.module);
                last.iter().any(|pattern| glob_match(pattern, &stem))
            }
            None => self.module_matches(frame) || self.function_matches(frame),
        }
    }

    /// Positions of the calls of a sequence category, when the sequence is found.
    pub fn sequence_positions(&self, significant: &[Frame]) -> Option<Vec<usize>> {
        if self.sequence.is_empty() {
            return None;
        }
        let window = &significant[..self.within.unwrap_or(MAX_FRAMES).min(significant.len())];
        let mut positions = Vec::new();
        let mut next = 0;
        for modules in &self.sequence {
            let found = window.iter().enumerate().skip(next).find(|(_, frame)| {
                let stem = module_stem(&frame.module);
                modules.iter().any(|pattern| glob_match(pattern, &stem))
            })?;
            positions.push(found.0);
            next = found.0 + 1;
        }
        Some(positions)
    }
}

/// A Windows service, recognised by the module that binds to it or by an object name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub id: String,
    #[serde(default)]
    pub callers: Vec<String>,
    #[serde(default)]
    pub names: Vec<String>,
}

impl Service {
    /// Whether an RPC caller module or an object name belongs to the service.
    pub fn matches(&self, caller: Option<&str>, name: &str) -> bool {
        caller.is_some_and(|caller| {
            let stem = module_stem(caller);
            self.callers
                .iter()
                .any(|pattern| glob_match(pattern, &stem))
        }) || self.names.iter().any(|pattern| glob_match(pattern, name))
    }
}

/// Content of `diagnostic-modules.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticData {
    /// Calls that only wait or enter the kernel.
    #[serde(default)]
    pub generic: Calls,
    pub category: Vec<Category>,
    #[serde(default)]
    pub service: Vec<Service>,
}

impl DiagnosticData {
    /// The calls of a thread after the generic ones at the top of its stack.
    pub fn significant<'a>(&self, frames: &'a [Frame]) -> &'a [Frame] {
        let skipped = frames
            .iter()
            .take_while(|frame| self.generic.matches(frame))
            .count();
        &frames[skipped..]
    }

    pub fn category(&self, id: &str) -> Option<&Category> {
        self.category.iter().find(|category| category.id == id)
    }
}

pub fn parse_data(text: &str) -> Result<DiagnosticData, String> {
    toml::from_str::<DiagnosticData>(text).map_err(|error| error.to_string())
}

/// The embedded data (empty if it cannot be read, which a test prevents).
pub fn data() -> &'static DiagnosticData {
    static DATA: OnceLock<DiagnosticData> = OnceLock::new();
    DATA.get_or_init(|| parse_data(DIAGNOSTIC_TOML).unwrap_or_default())
}

/// File name of a module path without its extension, lower case.
fn module_stem(name: &str) -> String {
    let file = name
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(name)
        .to_lowercase();
    match file.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_owned(),
        _ => file,
    }
}

/// Category of the calls of a thread.
pub fn classify(frames: &[Frame], data: &DiagnosticData) -> Option<String> {
    let significant = data.significant(frames);
    if let Some(category) = data
        .category
        .iter()
        .find(|category| category.sequence_positions(significant).is_some())
    {
        return Some(category.id.clone());
    }
    let main = || {
        data.category
            .iter()
            .filter(|category| !category.fallback && category.sequence.is_empty())
    };
    for frame in frames {
        if let Some(category) = main().find(|category| category.module_matches(frame)) {
            return Some(category.id.clone());
        }
    }
    for frame in frames {
        if let Some(category) = main().find(|category| category.function_matches(frame)) {
            return Some(category.id.clone());
        }
    }
    data.category
        .iter()
        .filter(|category| category.fallback)
        .find(|category| {
            frames
                .iter()
                .take(2)
                .any(|frame| category.function_matches(frame) || category.module_matches(frame))
        })
        .map(|category| category.id.clone())
}

/// Exports and code of a module file.
struct Image {
    bytes: Vec<u8>,
    /// (relative address, name), sorted by address.
    exports: Vec<(u64, String)>,
    /// (relative address, virtual size, file offset, raw size, executable).
    sections: Vec<(u64, u64, u64, u64, bool)>,
}

impl Image {
    fn read(path: &PathBuf) -> Option<Image> {
        if std::fs::metadata(path).ok()?.len() > MAX_MODULE_FILE {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let pe = goblin::pe::PE::parse(&bytes).ok()?;
        let mut exports: Vec<(u64, String)> = pe
            .exports
            .iter()
            .filter_map(|export| Some((export.rva as u64, export.name?.to_owned())))
            .collect();
        exports.sort();
        let sections = pe
            .sections
            .iter()
            .map(|section| {
                (
                    u64::from(section.virtual_address),
                    u64::from(section.virtual_size.max(section.size_of_raw_data)),
                    u64::from(section.pointer_to_raw_data),
                    u64::from(section.size_of_raw_data),
                    section.characteristics & EXECUTABLE_SECTION != 0,
                )
            })
            .collect();
        drop(pe);
        Some(Image {
            bytes,
            exports,
            sections,
        })
    }

    /// Nearest exported function at or before a relative address.
    fn function(&self, rva: u64) -> Option<String> {
        let index = self.exports.partition_point(|(address, _)| *address <= rva);
        let (address, name) = self.exports.get(index.checked_sub(1)?)?;
        (rva - address < MAX_EXPORT_DISTANCE).then(|| name.clone())
    }

    /// Whether a return address follows a call instruction in an executable section.
    fn follows_call(&self, rva: u64) -> bool {
        let Some(&(address, _, offset, raw, _)) =
            self.sections
                .iter()
                .find(|(address, size, _, _, executable)| {
                    *executable && rva >= *address && rva < address + size
                })
        else {
            return false;
        };
        let position = rva - address;
        if position < 7 || position > raw {
            return false;
        }
        let end = (offset + position) as usize;
        let Some(code) = self.bytes.get(end - 7..end) else {
            return false;
        };
        let at = |back: usize| code[7 - back];
        // call rel32; call [rip+disp32] / [reg+disp32]; call reg / [reg]; [reg+disp8] /
        // [sib]; [sib+disp8]; [sib+disp32].
        at(5) == 0xE8
            || (at(6) == 0xFF && (at(5) == 0x15 || at(5) & 0xF8 == 0x90))
            || (at(2) == 0xFF
                && (at(1) & 0xF8 == 0xD0
                    || (at(1) & 0xF8 == 0x10 && !matches!(at(1), 0x14 | 0x15))))
            || (at(3) == 0xFF && (at(2) & 0xF8 == 0x50 || at(2) == 0x14))
            || (at(4) == 0xFF && at(3) == 0x54)
            || (at(7) == 0xFF && at(6) == 0x94)
    }
}

/// Modules of the capture with their files, read once.
struct Modules<'a> {
    list: &'a MinidumpModuleList,
    resolve: &'a dyn Fn(&str) -> Option<PathBuf>,
    images: HashMap<u64, Option<Image>>,
}

impl Modules<'_> {
    /// The module of an address, with its base address.
    fn at(&self, address: u64) -> Option<(u64, String)> {
        let module = self.list.module_at_address(address)?;
        let name = module.code_file();
        let file = name.rsplit(['\\', '/']).next().unwrap_or(&name).to_owned();
        Some((module.base_address(), file))
    }

    fn image(&mut self, address: u64) -> Option<&Image> {
        let module = self.list.module_at_address(address)?;
        let base = module.base_address();
        let resolve = self.resolve;
        self.images
            .entry(base)
            .or_insert_with(|| resolve(&module.code_file()).and_then(|path| Image::read(&path)))
            .as_ref()
    }

    fn frame(&mut self, address: u64) -> Option<Frame> {
        let (base, module) = self.at(address)?;
        let function = self
            .image(address)
            .and_then(|image| image.function(address - base));
        Some(Frame { module, function })
    }

    /// Whether a stack value is a return address: inside a module, after a call
    /// instruction when the module file is known.
    fn is_return(&mut self, address: u64) -> bool {
        let Some((base, _)) = self.at(address) else {
            return false;
        };
        match self.image(address) {
            Some(image) => image.follows_call(address - base),
            None => true,
        }
    }
}

/// First calls of a thread: the instruction pointer, then the return addresses found on
/// the stack.
fn frames(modules: &mut Modules, ip: u64, sp: u64, stack: Option<&UnifiedMemory>) -> Vec<Frame> {
    let mut frames: Vec<Frame> = modules.frame(ip).into_iter().collect();
    let Some(stack) = stack else {
        return frames;
    };
    let end = stack.base_address().saturating_add(stack.size());
    let mut slot = sp.max(stack.base_address());
    let mut slots = 0;
    while frames.len() < MAX_FRAMES && slot + 8 <= end && slots < MAX_STACK_SLOTS {
        if let Some(value) = stack.get_memory_at_address::<u64>(slot)
            && modules.is_return(value)
            && let Some(frame) = modules.frame(value)
        {
            frames.push(frame);
        }
        slot += 8;
        slots += 1;
    }
    frames
}

/// Reads a capture. `resolve` gives the readable file of a module path of the capture.
pub fn summarize(
    bytes: &[u8],
    resolve: &dyn Fn(&str) -> Option<PathBuf>,
    data: &DiagnosticData,
) -> Result<CaptureContent, String> {
    let dump = Minidump::read(bytes).map_err(|error| error.to_string())?;
    let system = dump
        .get_stream::<MinidumpSystemInfo>()
        .map_err(|error| error.to_string())?;
    let misc = dump.get_stream::<MinidumpMiscInfo>().ok();
    let threads = dump
        .get_stream::<MinidumpThreadList>()
        .map_err(|error| error.to_string())?;
    let module_list = dump
        .get_stream::<MinidumpModuleList>()
        .unwrap_or_else(|_| MinidumpModuleList::new());
    let memory = dump.get_memory().unwrap_or_default();
    let infos = dump.get_stream::<MinidumpThreadInfoList>().ok();
    let mut modules = Modules {
        list: &module_list,
        resolve,
        images: HashMap::new(),
    };

    // Main thread (the oldest) and the busiest ones.
    let times = |id: u32| {
        infos
            .as_ref()
            .and_then(|infos| infos.get_thread_info(id))
            .map(|info| {
                (
                    info.raw.create_time,
                    (info.raw.user_time + info.raw.kernel_time) / 10_000,
                )
            })
    };
    let mut order: Vec<usize> = (0..threads.threads.len()).collect();
    let main = order
        .iter()
        .copied()
        .min_by_key(|index| {
            times(threads.threads[*index].raw.thread_id)
                .map_or((u64::MAX, *index), |(created, _)| (created, *index))
        })
        .unwrap_or(0);
    order.retain(|index| *index != main);
    order.sort_by_key(|index| {
        std::cmp::Reverse(times(threads.threads[*index].raw.thread_id).map_or(0, |(_, cpu)| cpu))
    });
    let chosen = std::iter::once(main)
        .chain(order.into_iter().take(BUSY_THREADS))
        .filter(|index| *index < threads.threads.len());

    let mut summaries = Vec::new();
    for index in chosen {
        let thread = &threads.threads[index];
        let Some(context) = thread.context(&system, misc.as_ref()) else {
            continue;
        };
        let stack = thread.stack_memory(&memory);
        let frames = frames(
            &mut modules,
            context.get_instruction_pointer(),
            context.get_stack_pointer(),
            stack.as_ref(),
        );
        let id = thread.raw.thread_id;
        summaries.push(ThreadSummary {
            id,
            main: index == main,
            cpu_ms: times(id).map_or(0, |(_, cpu)| cpu),
            category: classify(&frames, data),
            frames,
        });
    }

    let exception = dump
        .get_stream::<MinidumpException>()
        .ok()
        .map(|exception| {
            let record = &exception.raw.exception_record;
            let address = exception
                .context(&system, misc.as_ref())
                .map_or(record.exception_address, |context| {
                    context.get_instruction_pointer()
                });
            ExceptionSummary {
                code: record.exception_code,
                frame: modules.frame(address),
            }
        });
    Ok(CaptureContent {
        threads: summaries,
        exception,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use minidump_synth::{
        DumpString, Memory, Module as SynthModule, SynthMinidump, SystemInfo, Thread, amd64_context,
    };
    use test_assembler::{Endian, Section};

    use super::*;

    const BASE_GAME: u64 = 0x1_4000_0000;
    const BASE_WS2: u64 = 0x7FF8_0000_0000;
    const BASE_NTDLL: u64 = 0x7FF9_0000_0000;

    fn module(base: u64, size: u32, name: &DumpString) -> SynthModule {
        SynthModule::new(Endian::Little, base, size, name, 0, 0, None)
    }

    /// A program whose main thread waits in ntdll, called from ws2_32, called from the
    /// game; a second thread runs in the game.
    fn capture() -> Vec<u8> {
        let stack_address = 0x10_0000u64;
        let stack = Section::with_endian(Endian::Little)
            .D64(0x1234) // not an address of a module
            .D64(BASE_WS2 + 0x2050)
            .D64(0)
            .D64(BASE_GAME + 0x1500)
            .D64(BASE_GAME + 0x1800);
        let stack = Memory::with_section(stack, stack_address);
        let context = amd64_context(Endian::Little, BASE_NTDLL + 0x40, stack_address);
        let main = Thread::new(Endian::Little, 1, &stack, &context);
        let other_stack =
            Memory::with_section(Section::with_endian(Endian::Little).D64(0), 0x20_0000);
        let other_context = amd64_context(Endian::Little, BASE_GAME + 0x900, 0x20_0000);
        let other = Thread::new(Endian::Little, 2, &other_stack, &other_context);
        let arch = minidump::format::ProcessorArchitecture::PROCESSOR_ARCHITECTURE_AMD64 as u16;
        let system = SystemInfo::new(Endian::Little).set_processor_architecture(arch);
        let names = [
            DumpString::new(r"D:\Jeux\Game\Game.exe", Endian::Little),
            DumpString::new(r"C:\Windows\System32\WS2_32.dll", Endian::Little),
            DumpString::new(r"C:\Windows\System32\ntdll.dll", Endian::Little),
        ];
        let dump = SynthMinidump::with_endian(Endian::Little)
            .add_thread(main)
            .add(context)
            .add_thread(other)
            .add(other_context)
            .add_memory(stack)
            .add_memory(other_stack)
            .add_module(module(BASE_GAME, 0x10_0000, &names[0]))
            .add_module(module(BASE_WS2, 0x10_0000, &names[1]))
            .add_module(module(BASE_NTDLL, 0x10_0000, &names[2]))
            .add_system_info(system);
        let dump = names.into_iter().fold(dump, SynthMinidump::add);
        dump.finish().unwrap()
    }

    fn frame(module: &str, function: Option<&str>) -> Frame {
        Frame {
            module: module.to_owned(),
            function: function.map(str::to_owned),
        }
    }

    /// Main thread of Signalis, frozen at startup in a sandbox without `OpenBluetooth`.
    pub(crate) fn signalis_frames() -> Vec<Frame> {
        vec![
            frame("ntdll.dll", Some("ZwDeviceIoControlFile")),
            frame("SbieDll.dll", None),
            frame("RPCRT4.dll", None),
            frame("RPCRT4.dll", Some("RpcBindingFromStringBindingW")),
            frame("RPCRT4.dll", Some("I_RpcNegotiateTransferSyntax")),
            frame("RPCRT4.dll", Some("NDRSContextUnmarshall2")),
            frame("BluetoothApis.dll", None),
            frame("UnityPlayer.dll", None),
        ]
    }

    #[test]
    fn the_embedded_data_is_valid() {
        let data = data();
        assert!(data.category.len() >= 8);
        assert!(
            data.category
                .iter()
                .any(|category| category.id == "wait" && category.fallback)
        );
        assert!(data.category("sandbox_ipc").is_some());
        assert!(data.service.iter().any(|service| service.id == "bthserv"));
        assert!(!data.generic.functions.is_empty());
        assert!(parse_data("[[category]]\nid = 'x'\nunknown = 1").is_err());
        let bluetooth = data
            .service
            .iter()
            .find(|service| service.id == "bthserv")
            .unwrap();
        assert!(bluetooth.matches(Some("BluetoothApis.dll"), "ncalrpc:"));
        assert!(bluetooth.matches(None, r"\rpc control\bthserv"));
        assert!(!bluetooth.matches(Some("Game.exe"), "ncalrpc:"));
        let audio = data
            .service
            .iter()
            .find(|service| service.id == "audiosrv")
            .unwrap();
        assert!(audio.matches(None, r"\rpc control\audioclientrpc"));
    }

    #[test]
    fn a_sandbox_layer_under_an_rpc_call_is_a_sandbox_restriction() {
        let data = data();
        let frames = signalis_frames();
        let significant = data.significant(&frames);
        assert_eq!(significant[0].module, "SbieDll.dll");
        assert_eq!(classify(&frames, data).as_deref(), Some("sandbox_ipc"));
        let sequence = data.category("sandbox_ipc").unwrap();
        assert_eq!(sequence.sequence_positions(significant), Some(vec![0, 1]));
        // Too deep in the stack: not a restriction of the sandbox.
        let deep: Vec<Frame> = std::iter::repeat_n(frame("Game.exe", None), 6)
            .chain([frame("SbieDll.dll", None), frame("combase.dll", None)])
            .collect();
        assert_ne!(classify(&deep, data).as_deref(), Some("sandbox_ipc"));
        // SbieDll alone (a hooked file call) is not either.
        let file = [
            frame("ntdll.dll", Some("NtReadFile")),
            frame("SbieDll.dll", None),
        ];
        assert_eq!(classify(&file, data).as_deref(), Some("files"));
    }

    #[test]
    fn threads_are_classified_by_their_first_calls() {
        let list = data();
        let network = [
            frame("ntdll.dll", Some("NtWaitForSingleObject")),
            frame("KERNELBASE.dll", Some("WaitForSingleObjectEx")),
            frame("mswsock.dll", None),
            frame("ws2_32.dll", Some("connect")),
            frame("UnityPlayer.dll", None),
        ];
        assert_eq!(classify(&network, list).as_deref(), Some("network"));
        let graphics = [frame("ntdll.dll", None), frame("nvwgf2umx.dll", None)];
        assert_eq!(classify(&graphics, list).as_deref(), Some("graphics"));
        let files = [
            frame("ntdll.dll", Some("NtReadFile")),
            frame("KERNELBASE.dll", Some("ReadFile")),
            frame("Game.exe", None),
        ];
        assert_eq!(classify(&files, list).as_deref(), Some("files"));
        let wait = [
            frame("ntdll.dll", Some("NtDelayExecution")),
            frame("KERNELBASE.dll", Some("SleepEx")),
            frame("Game.exe", None),
        ];
        assert_eq!(classify(&wait, list).as_deref(), Some("wait"));
        assert_eq!(classify(&[frame("Game.exe", None)], list), None);
        assert_eq!(classify(&[], list), None);
    }

    #[test]
    fn a_capture_gives_the_modules_of_the_first_calls() {
        let bytes = capture();
        let content = summarize(&bytes, &|_| None, data()).unwrap();
        assert_eq!(content.threads.len(), 2);
        let main = &content.threads[0];
        assert!(main.main);
        assert_eq!(main.id, 1);
        let modules: Vec<&str> = main.frames.iter().map(|f| f.module.as_str()).collect();
        assert_eq!(modules, ["ntdll.dll", "WS2_32.dll", "Game.exe", "Game.exe"]);
        // Module files unknown: no function names.
        assert!(main.frames.iter().all(|frame| frame.function.is_none()));
        assert_eq!(main.category.as_deref(), Some("network"));
        assert_eq!(content.threads[1].frames.len(), 1);
        assert_eq!(content.threads[1].category, None);
        assert!(content.exception.is_none());
        assert!(summarize(b"not a capture", &|_| None, data()).is_err());
    }

    #[test]
    fn return_addresses_follow_a_call() {
        let mut bytes = vec![0x90u8; 64];
        bytes[10] = 0xE8; // call rel32 ending at 15
        bytes[30] = 0xFF; // call qword ptr [rip+disp32] ending at 36
        bytes[31] = 0x15;
        bytes[50] = 0xFF; // call rax ending at 52
        bytes[51] = 0xD0;
        let image = Image {
            bytes,
            exports: vec![(0x1000, "first".into()), (0x1020, "second".into())],
            sections: vec![(0x1000, 0x40, 0, 0x40, true)],
        };
        assert!(image.follows_call(0x1000 + 15));
        assert!(image.follows_call(0x1000 + 36));
        assert!(image.follows_call(0x1000 + 52));
        assert!(!image.follows_call(0x1000 + 20));
        assert!(!image.follows_call(0x1000 + 3));
        assert!(!image.follows_call(0x5000));
        assert_eq!(image.function(0x1010).as_deref(), Some("first"));
        assert_eq!(image.function(0x1025).as_deref(), Some("second"));
        assert_eq!(image.function(0x0FFF), None);
        assert_eq!(image.function(0x1020 + MAX_EXPORT_DISTANCE), None);
    }
}
