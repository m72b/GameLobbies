use super::*;

#[test]
fn derives_titles_from_package_names() {
    assert_eq!(title("Microsoft.MinecraftUWP"), "Minecraft UWP");
    assert_eq!(title("Microsoft.Halo_MCC"), "Halo MCC");
    assert_eq!(title("Solo"), "Solo");
}

#[cfg(windows)]
#[test]
fn lists_installed_packages() {
    let packages = list_packages().unwrap();
    assert!(
        !packages.is_empty(),
        "every Windows install has app packages"
    );
}
