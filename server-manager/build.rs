fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("icon.ico");
        res.set("ProductName", "SPEAK2MUCH Server");
        res.set(
            "FileDescription",
            "SPEAK2MUCH Server - run your own voice chat servers",
        );
        res.set("CompanyName", "SPEAK2MUCH contributors");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icon not embedded: {e}");
        }
    }
}
