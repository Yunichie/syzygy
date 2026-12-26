use std::ffi::c_void;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::ops::Range;

const DONT_NEED: i32 = 4;
#[cfg(target_os = "android")]
const PURGE: i32 = -101;
#[cfg(target_os = "android")]
const PURGE_ALL: i32 = -104;

unsafe extern "C" {
    fn madvise(start: *mut c_void, length: usize, advice: i32) -> i32;
    #[cfg(target_os = "android")]
    fn mallopt(option: i32, value: i32) -> i32;
}

struct Map<'a> {
    range: Range<usize>,
    is_read_only: bool,
    path: &'a str,
}

fn read_map(line: &str) -> Option<Map<'_>> {
    let mut fields = line.split_ascii_whitespace();
    let (start, end) = fields.next()?.split_once('-')?;
    let address = |text| usize::from_str_radix(text, 16).ok();
    let range = address(start)?..address(end)?;
    let is_read_only = matches!(fields.next()?, "r--p" | "r-xp");
    Some(Map {
        range,
        is_read_only,
        path: fields.nth(3).filter(|path| path.starts_with('/'))?,
    })
}

fn path_at(maps: impl BufRead, address: usize) -> Option<String> {
    let mut lines = maps.lines().map_while(Result::ok);
    lines.find_map(|line| {
        let map = read_map(&line).filter(|map| map.range.contains(&address))?;
        Some(map.path.to_owned())
    })
}

fn unchanged_maps(smaps: impl BufRead, path: &str) -> Vec<Range<usize>> {
    let mut unchanged = Vec::new();
    let mut last = None;
    for line in smaps.lines().map_while(Result::ok) {
        if line.contains('-') && line.starts_with(|digit: char| digit.is_ascii_hexdigit()) {
            last = read_map(&line)
                .filter(|map| map.is_read_only && map.path == path)
                .map(|map| map.range);
        } else if let Some(size) = line.strip_prefix("Anonymous:") {
            let is_unchanged = size.trim() == "0 kB";
            unchanged.extend(last.take().filter(|_| is_unchanged));
        }
    }
    unchanged
}

#[uniffi::export]
pub fn give_back_memory() {
    let open = |name| File::open(name).map(BufReader::new);
    let here = give_back_memory as fn() as usize;
    let path = open("/proc/self/maps").map(|maps| path_at(maps, here));
    if let (Ok(Some(path)), Ok(smaps)) = (path, open("/proc/self/smaps")) {
        for range in unchanged_maps(smaps, &path) {
            let start = std::ptr::with_exposed_provenance_mut(range.start);
            // SAFETY: nothing in this range differs from the file behind it and nothing can
            // write to it, so every page is read from the file again when it is next needed.
            unsafe { madvise(start, range.len(), DONT_NEED) };
        }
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
10000-12000 r--p 00001000 fe:01 77                         /data/app/base.apk
Size:                  8 kB
Anonymous:             0 kB
VmFlags: rd mr mw me
12000-14000 r-xp 00003000 fe:01 77                         /data/app/base.apk
Anonymous:             0 kB
14000-15000 r--p 00005000 fe:01 77                         /data/app/base.apk
Anonymous:             4 kB
15000-16000 rw-p 00006000 fe:01 77                         /data/app/base.apk
Anonymous:             0 kB
16000-17000 r--s 00007000 fe:01 77                         /data/app/base.apk
Anonymous:             0 kB
17000-18000 r--p 00000000 fe:01 78                         /data/app/other.apk
Anonymous:             0 kB
18000-19000 r--p 00000000 00:00 0                          [anon:.bss]
Anonymous:             0 kB
19000-1a000 r--p 00000000 00:00 0
Anonymous:             0 kB
";

    #[test]
    fn only_unchanged_pages_of_the_own_file_are_given_back() {
        let path = path_at(SMAPS.as_bytes(), 0x12345);
        assert_eq!(path.as_deref(), Some("/data/app/base.apk"));
        assert_eq!(path_at(SMAPS.as_bytes(), 0x19010), None);
        assert_eq!(path_at(SMAPS.as_bytes(), 0x9000), None);
        assert_eq!(
            unchanged_maps(SMAPS.as_bytes(), "/data/app/base.apk"),
            [0x10000..0x12000, 0x12000..0x14000]
        );
        assert!(unchanged_maps(&b"10000 r--p\nAnonymous: 0 kB\n"[..], "").is_empty());
    }

    #[test]
    fn code_and_constants_come_back() {
        let resident = || {
            let smaps = std::fs::read_to_string("/proc/self/smaps").expect("smaps");
            let path = path_at(smaps.as_bytes(), give_back_memory as fn() as usize);
            let path = path.expect("the test's own file");
            let mut is_own = false;
            let mut resident_kb = 0;
            for line in smaps.lines() {
                if let Some(map) = read_map(line) {
                    is_own = map.path == path;
                } else if let Some(size) = line.strip_prefix("Rss:").filter(|_| is_own) {
                    let size = size.trim().trim_end_matches(" kB");
                    resident_kb += size.parse::<u32>().expect("a size");
                }
            }
            resident_kb
        };
        let shrinks = || {
            let before_kb = resident();
            give_back_memory();
            resident() < before_kb
        };
        assert!((0..50).any(|_| shrinks()));
        assert_eq!(format!("{:.3}", 2.0_f64.sqrt()), "1.414");
    }
}
