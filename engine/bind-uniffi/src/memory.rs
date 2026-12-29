use std::ffi::c_void;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::ops::Range;
use std::slice;

use libc::{
    _SC_PAGESIZE, MADV_DONTDUMP, MADV_DONTNEED, PT_LOAD, dl_iterate_phdr, dl_phdr_info, madvise,
    sysconf,
};

#[cfg(target_os = "android")]
const PURGE: i32 = -101;
#[cfg(target_os = "android")]
const PURGE_ALL: i32 = -104;

#[cfg(target_os = "android")]
unsafe extern "C" {
    fn mallopt(option: i32, value: i32) -> i32;
}

#[derive(Debug, PartialEq)]
struct Map {
    range: Range<usize>,
    is_app_code: bool,
}

fn read_map(line: &str) -> Option<Map> {
    let mut fields = line.split_ascii_whitespace();
    let (start, end) = fields.next()?.split_once('-')?;
    let address = |text| usize::from_str_radix(text, 16).ok();
    let range = address(start)?..address(end)?;
    let is_read_only = matches!(fields.next()?, "r--p" | "r-xp");
    let path = fields.nth(3).filter(|path| path.starts_with('/'))?;
    is_read_only.then_some(Map {
        range,
        is_app_code: path.starts_with("/data/app/") && path.ends_with(".apk"),
    })
}

fn unchanged_maps(smaps: impl BufRead) -> Vec<Map> {
    let mut unchanged = Vec::new();
    let mut last = None;
    for line in smaps.lines().map_while(Result::ok) {
        if line.contains('-') && line.starts_with(|digit: char| digit.is_ascii_hexdigit()) {
            last = read_map(&line);
        } else if let Some((name, size)) = line.split_once(':') {
            let is_empty = size.trim() == "0 kB";
            match name {
                "Anonymous" => last = last.filter(|_| is_empty),
                "Swap" => unchanged.extend(last.take().filter(|_| is_empty)),
                _ => {}
            }
        }
    }
    unchanged
}

fn give_back(range: &Range<usize>) {
    let start = std::ptr::with_exposed_provenance_mut(range.start);
    // SAFETY: the callers pass a file that stays mapped here. Nothing in the range differs from
    // that file and nothing can write to it, so its pages are read again when next needed.
    unsafe { madvise(start, range.len(), MADV_DONTNEED) };
}

fn page_bytes() -> Option<usize> {
    // SAFETY: `sysconf` only takes a number, and answers a name it doesn't know with -1.
    let bytes = usize::try_from(unsafe { sysconf(_SC_PAGESIZE) });
    bytes.ok().filter(|bytes| *bytes > 0)
}

pub(crate) fn narrow_page_faults(range: &Range<usize>, pages: usize) {
    let Some(page_bytes) = page_bytes() else {
        return;
    };
    let window_bytes = pages * page_bytes;
    let first = range.start.next_multiple_of(2 * window_bytes);
    for start in (first..range.end).step_by(2 * window_bytes) {
        // SAFETY: the advice only keeps these pages out of core dumps. Every other window has it,
        // so each window is a mapping of its own, and a page fault never reads past its mapping.
        unsafe {
            madvise(
                std::ptr::with_exposed_provenance_mut(start),
                window_bytes.min(range.end - start),
                MADV_DONTDUMP,
            )
        };
    }
}

unsafe extern "C" fn give_back_library(
    library: *mut dl_phdr_info,
    _: usize,
    unchanged: *mut c_void,
) -> i32 {
    // SAFETY: the linker keeps the library loaded until this function returns, and
    // `give_back_memory` passes its list of maps.
    let (library, unchanged) = unsafe { (&*library, &*unchanged.cast::<Vec<Map>>()) };
    if library.dlpi_phdr.is_null() {
        return 0;
    }
    // SAFETY: the linker gives the address and the number of the headers of a loaded library.
    let headers =
        unsafe { slice::from_raw_parts(library.dlpi_phdr, usize::from(library.dlpi_phnum)) };
    let segment = |header: &libc::Elf64_Phdr| {
        let start = library.dlpi_addr.wrapping_add(header.p_vaddr);
        let end = start.checked_add(header.p_memsz)?;
        Some(usize::try_from(start).ok()?..usize::try_from(end).ok()?)
    };
    let loaded = headers.iter().filter(|header| header.p_type == PT_LOAD);
    let segments: Vec<_> = loaded.filter_map(segment).collect();
    let overlaps = |range: &Range<usize>, address: &Range<usize>| {
        range.start < address.end && address.start < range.end
    };
    let here = give_back_memory as fn() as usize;
    let is_own = segments.iter().any(|segment| segment.contains(&here));
    for Map { range, .. } in unchanged {
        if segments.iter().any(|segment| overlaps(range, segment)) {
            give_back(range);
            if is_own {
                narrow_page_faults(range, 1);
            }
        }
    }
    0
}

#[uniffi::export]
pub fn give_back_memory() {
    if let Ok(smaps) = File::open("/proc/self/smaps") {
        let mut unchanged = unchanged_maps(BufReader::new(smaps));
        for map in unchanged.iter().filter(|map| map.is_app_code) {
            give_back(&map.range);
            narrow_page_faults(&map.range, 1);
        }
        // SAFETY: the function gets the list that it expects, and only during this call.
        unsafe { dl_iterate_phdr(Some(give_back_library), (&raw mut unchanged).cast()) };
    }
    #[cfg(target_os = "android")]
    // SAFETY: `mallopt` only takes two numbers, and refuses an option it doesn't know.
    unsafe {
        if mallopt(PURGE_ALL, 0) == 0 {
            mallopt(PURGE, 0);
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMAPS: &str = "\
10000-12000 r--p 00001000 fe:01 77                         /data/app/a/base.apk
Size:                  8 kB
Anonymous:             0 kB
Swap:                  0 kB
12000-14000 r-xp 00003000 fe:01 77                         /data/app/a/lib/x.so
VmFlags: rd ex mr mw me
Anonymous:             0 kB
Swap:                  0 kB
14000-15000 r--p 00005000 fe:01 77                         /data/app/a/lib/x.so
Anonymous:             4 kB
Swap:                  0 kB
15000-16000 rw-p 00006000 fe:01 77                         /data/app/a/lib/x.so
Anonymous:             0 kB
Swap:                  0 kB
16000-17000 r--s 00007000 fe:01 77                         /data/app/a/base.apk
Anonymous:             0 kB
Swap:                  0 kB
17000-18000 r--p 00000000 fe:01 78                         /system/framework/x.apk
Anonymous:             0 kB
Swap:                  0 kB
18000-19000 r--p 00000000 00:00 0                          [anon:.bss]
Anonymous:             0 kB
Swap:                  0 kB
19000-1a000 r--p 00000000 00:00 0
Anonymous:             0 kB
Swap:                  0 kB
1a000-1b000 r--p 00005000 fe:01 77                         /data/app/a/lib/x.so
Anonymous:             0 kB
Swap:                  4 kB
";

    fn own_maps() -> Vec<(Range<usize>, u32)> {
        let smaps = std::fs::read_to_string("/proc/self/smaps").expect("smaps");
        let here = give_back_memory as fn() as usize;
        let own = smaps.lines().find(|line| {
            let map = read_map(line);
            map.is_some_and(|map| map.range.contains(&here))
        });
        let path = own.and_then(|line| line.split_ascii_whitespace().nth(5));
        let path = path.expect("the test's own file");
        let mut maps = Vec::new();
        let mut last = None;
        for line in smaps.lines() {
            if let Some(map) = read_map(line) {
                last = line.ends_with(path).then_some(map.range);
            } else if let Some(size) = line.strip_prefix("Rss:") {
                let size = size.trim().trim_end_matches(" kB").parse();
                maps.extend(last.take().zip(size.ok()));
            }
        }
        maps
    }

    #[test]
    fn only_unchanged_read_only_files_are_given_back() {
        let map = |range, is_app_code| Map { range, is_app_code };
        assert_eq!(
            unchanged_maps(SMAPS.as_bytes()),
            [
                map(0x10000..0x12000, true),
                map(0x12000..0x14000, false),
                map(0x17000..0x18000, false),
            ]
        );
        assert!(unchanged_maps(&b"10000 r--p\nAnonymous: 0 kB\nSwap: 0 kB\n"[..]).is_empty());
    }

    #[test]
    fn code_and_constants_come_back_page_by_page() {
        let resident_kb = || own_maps().iter().map(|map| map.1).sum::<u32>();
        let shrinks = || {
            let before_kb = resident_kb();
            give_back_memory();
            resident_kb() < before_kb
        };
        assert!((0..50).any(|_| shrinks()));
        assert_eq!(format!("{:.3}", 2.0_f64.sqrt()), "1.414");
        let maps = own_maps();
        let here = give_back_memory as fn() as usize;
        let own = maps.iter().find(|(range, _)| range.contains(&here));
        let [length, page_bytes] =
            [own.map(|(range, _)| range.len()), page_bytes()].map(Option::unwrap);
        assert!(length <= 2 * page_bytes, "{length}");
        give_back_memory();
        assert_eq!(own_maps().len(), maps.len());
    }
}
