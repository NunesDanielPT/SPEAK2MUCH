fn main() {
    #[cfg(windows)]
    {
        // system sound for lives without our own sound (process loopback, exclude mode)
        println!("cargo:rerun-if-changed=src/win_loopback.cpp");
        cc::Build::new()
            .cpp(true)
            .file("src/win_loopback.cpp")
            .flag_if_supported("/std:c++17")
            .flag_if_supported("/EHsc")
            .compile("s2m_loopback");
        println!("cargo:rustc-link-lib=mmdevapi");
        println!("cargo:rustc-link-lib=ole32");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "SPEAK2MUCH");
        res.set(
            "FileDescription",
            "SPEAK2MUCH - voice chat with P2P screen sharing",
        );
        res.set("CompanyName", "SPEAK2MUCH contributors");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icon not embedded: {e}");
        }
    }
}
