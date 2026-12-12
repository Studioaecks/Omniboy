//! What the built program file itself must carry.

/// On Windows the program file shows Omniboy's icon in file lists. The
/// build script puts it there without any tool but the linker, so this
/// looks for it in the finished file: the smallest size, exactly as the
/// icon is drawn.
#[test]
#[cfg(all(windows, target_env = "msvc"))]
fn the_program_file_carries_omniboys_icon() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_omniboy")).unwrap();
    let file = omniboy::icon::ico();
    // The icon file lists its four sizes in 6 + 4 x 16 bytes; the first
    // image follows, and its length is 8 bytes into its line of the list.
    let length = u32::from_le_bytes(file[14..18].try_into().unwrap()) as usize;
    let small = &file[70..70 + length];
    let found = program
        .windows(small.len())
        .any(|part| part[..8] == small[..8] && part == small);
    assert!(found, "the icon is not in the program file");
}

/// Everywhere, the icon the window shows is a square the system accepts:
/// four bytes for every pixel.
#[test]
fn the_window_icon_is_a_whole_square() {
    for times in [1, 2, 4] {
        let side = omniboy::icon::SIDE * times;
        assert_eq!(omniboy::icon::rgba(times).len(), side * side * 4);
    }
}
