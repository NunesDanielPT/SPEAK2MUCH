fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "SPEAK2MUCH");
        res.set("FileDescription", "SPEAK2MUCH - voz e partilha de ecrã P2P");
        res.set("CompanyName", "NunesDanielPT");
        if let Err(e) = res.compile() {
            println!("cargo:warning=ícone não embebido: {e}");
        }
    }
}
