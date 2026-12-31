The terminal part of Ghostty 1.1.0 (MIT licence), built once so that building quick-assistant needs no Zig and no downloads.

To build it again, put Zig 0.17 on the PATH and build any small program that uses
`libghostty-vt = { git = "https://github.com/Uzaaft/libghostty-rs", rev = "d02969b", features = ["vendored"] }`
with `LIBGHOSTTY_VT_SYS_OPTIMIZE=ReleaseSafe`. Then copy `libghostty-vt.a` and `include/` from its `target` folder to here.
Always change `rev` in `Cargo.toml` and these files together.
