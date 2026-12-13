#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    let _ = megillah_fuzz::render_epub_chapter(input);
});
