fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/icons/noos-flasher.ico");
        println!("cargo:rerun-if-changed=packaging/noos-flasher.exe.manifest");

        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icons/noos-flasher.ico");
        res.set_manifest_file("packaging/noos-flasher.exe.manifest");
        res.set("ProductName", "Noos Flasher");
        res.set(
            "FileDescription",
            "Créateur de clés USB bootables Linux (DD) et Windows 10/11 UEFI avec Debloat Studio",
        );
        res.set("LegalCopyright", "© 2024-2026 Axel Valens (MIT)");
        if let Err(err) = res.compile() {
            panic!("Échec de compilation des ressources Windows (.ico / manifeste UAC) : {err}");
        }
    }
}
