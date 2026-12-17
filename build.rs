fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("CompanyName", "Unai78o");
        res.set("ProductName", "FICSIT CAD - Satisfactory Factory Planner");
        res.set(
            "FileDescription",
            "FICSIT CAD: Ultralight Satisfactory Factory Planner & Optimizer",
        );
        res.set("LegalCopyright", "Copyright (c) 2026 Unai78o");
        res.set("OriginalFilename", "satisfactory-planner.exe");
        res.compile().expect("Failed to compile Windows resources");
    }
}
