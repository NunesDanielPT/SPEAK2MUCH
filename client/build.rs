fn main() {
    #[cfg(windows)]
    {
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
