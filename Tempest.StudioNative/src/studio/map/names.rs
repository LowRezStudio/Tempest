//! The maps' names in game, by their package: the Launcher's list
//! (`Tempest.Launcher/src/lib/data/maps.json`), and the ones it leaves out
//! where the package's name says which map it is.

/// (package in lower case, name, mode, its picture in `LoadingScreen_SF`).
const MAPS: [(&str, &str, &str, &str); 86] = [
    ("amm_p", "Ascension Peak", "Siege", "loading_ascensionpeak"),
    ("bmm_p_v01", "Brightmarsh", "Siege", "loading_atrium"),
    ("bmo_p_v01", "Brightmarsh", "Onslaught", "loading_atrium"),
    ("de_siege_p", "Shattered Desert", "Siege", "loading_shattereddesert"),
    ("dm_abyss_abyss", "Abyss", "Team Deathmatch", "loading_abyss"),
    ("dm_abyss_throne", "Throne", "Team Deathmatch", "loading_throne"),
    ("dm_dragon_firefall", "Dragon Arena", "Team Deathmatch", "loading_dragonsarena"),
    ("dm_ice_junction", "Snowfall Junction", "Team Deathmatch", "loading_icearena"),
    ("dm_keep_district", "Trade District", "Team Deathmatch", "loading_tradedistrict"),
    ("dragon_siege_p", "Og Warder's Gate", "Siege", "loading_dragonsiege"),
    ("fmm_mill_p_v04", "Timber Mill", "Siege", "loading_spiral"),
    ("fmm_p_dock_v02", "Fish Market", "Siege", "loading_village"),
    ("fmm_p_v01_siegeonly", "Enchanted Forest", "Siege", "loading_enchantedforest"),
    ("fmm_p_v02", "Timber Mill", "Siege", "loading_spiral"),
    ("fpm_p_v01", "Greenwood Outpost", "Payload", "loading_payload_forest"),
    ("imm_mines_p_v04", "Ice Mines", "Siege", "loading_nrmines"),
    ("imm_p_igloo_v02", "Frozen Guard", "Siege", "loading_nrigloo"),
    ("imm_p_mine_v02", "Ice Mines", "Siege", "loading_nrmines"),
    ("iom_p_v01", "Snowfall Junction", "Onslaught", "loading_icearena"),
    ("ipm_p_v01", "Frostbite Cavern", "Payload", "loading_frostbitecaverns"),
    ("kmm_p_v01", "Stone Keep", "Siege", "loading_castle"),
    ("kmo_p", "Magistrate's Archives", "Onslaught", "loading_archives"),
    ("kmt_p", "Trade District", "Team Deathmatch", "loading_tradedistrict"),
    ("koth_pirate_v2_p", "Marauder's Port", "King of the Hill", "loadingscreen_koth_maraudersport"),
    ("koth_snowfalljunction_p", "Snowfall Junction", "King of the Hill", "loadingscreen_koth_snowfalljunction"),
    ("koth_tradedistrict_p", "Trade District", "King of the Hill", "loadingscreen_koth_tradedistrict"),
    ("ktm_tdv2_p", "Trade District", "Team Deathmatch", "loading_tradedistrict"),
    ("mav2_koth_keep_archive", "Magistrate's Archives", "King of the Hill", "loadingscreen_koth_magistrateachives"),
    ("on_foremansrise_p", "Foreman's Rise", "Onslaught", "loading_quarry_onslaught"),
    ("on_maraudersport_p", "Marauder's Port", "Onslaught", "loading_maraudersport"),
    ("on_mav2_magistratesarchives_p", "Magistrate's Archives", "Onslaught", "loading_archives"),
    ("on_primalcourt_p", "Primal Court", "Onslaught", "loading_tropicalarena"),
    ("on_snowfalljunction_p", "Snowfall Junction", "Onslaught", "loading_icearena"),
    ("pirate_v2_p", "Marauder's Port", "Onslaught", "loading_maraudersport"),
    ("pve_brightmarsh", "Brightmarsh", "PvE", "loading_atrium"),
    ("pve_marauders", "Marauder's Port", "PvE", "loading_maraudersport"),
    ("pve_marauders_hard", "Marauder's Port (hard)", "PvE", "loading_maraudersport"),
    ("pve_primalcourt", "Primal Court", "PvE", "loading_tropicalarena"),
    ("qmm_p_v01", "Splitstone Quarry", "Siege", "loading_quarry"),
    ("qmo_p", "Foreman's Rise", "Onslaught", "loading_quarry_onslaught"),
    ("s_celestialfortress_p", "Dawnforge", "Siege", "loading_dawnforge"),
    ("se_asiatic_peak", "Ascension Peak", "Siege", "loading_ascensionpeak"),
    ("se_tropic_isle", "Frog Isle", "Siege", "loading_isle"),
    ("sg_ascensionpeak_p", "Ascension Peak", "Siege", "loading_ascensionpeak"),
    ("sg_bazaar_p", "Bazaar", "Siege", "loading_bazaar"),
    ("sg_brightmarsh_p", "Brightmarsh", "Siege", "loading_atrium"),
    ("sg_fishmarket_p", "Fish Market", "Siege", "loading_village"),
    ("sg_frogisle_p", "Frog Isle", "Siege", "loading_isle"),
    ("sg_frogisle_v2_p", "Frog Isle", "Siege", "loading_isle"),
    ("sg_frozenguard_p", "Frozen Guard", "Siege", "loading_nrigloo"),
    ("sg_icemines_p", "Ice Mines", "Siege", "loading_nrmines"),
    ("sg_jaguarfalls_p", "Jaguar Falls", "Siege", "loading_temple"),
    ("sg_jaguarfalls_rework_p", "Jaguar Falls", "Siege", "loading_temple"),
    ("sg_serpentbeach_p", "Serpent Beach", "Siege", "loading_beach"),
    ("sg_serpentbeach_rw_p", "Serpent Beach (R)", "Siege", "loading_beachv2"),
    ("sg_shattereddesert_p", "Shattered Desert", "Siege", "loading_shattereddesert"),
    ("sg_splitstonequarry_p", "Splitstone Quarry", "Siege", "loading_quarry"),
    ("sg_stonekeep_p", "Og Stone Keep", "Siege", "loading_castle"),
    ("sg_stonekeep_v2_day_p", "Stone Keep Day", "Siege", "loading_stonekeep_day"),
    ("sg_stonekeep_v2_p", "Stone Keep", "Siege", "loading_stonekeep_night"),
    ("sg_timbermill_p", "Og Timber Mill", "Siege", "loading_spiral"),
    ("sg_wardersgate_p", "Og Warder's Gate", "Siege", "loading_wardersgatev1"),
    ("sg_wardersgatev2_p", "Warder's Gate", "Siege", "loading_dragonsiege"),
    ("sga_sg_frozenguard_p", "Frozen Guard (R)", "Siege", "loading_nrigloo"),
    ("sga_timbermill_new_p", "Timber Mill", "Siege", "loading_spiral"),
    ("sgb_brightmarsh_p", "Brightmarsh", "Siege", "loading_atrium"),
    ("sgb_jaguarfalls_rework_p", "Jaguar Falls", "Siege", "loading_temple"),
    ("sgb_serpentbeach_p", "Serpent Beach", "Siege", "loading_beach"),
    ("sgb_splitstonequarry_p", "Splitstone Quarry", "Siege", "loading_quarry"),
    ("shootingrange_p", "Shooting Range", "Training", "loading_shootinggallery"),
    ("td_abyss_p", "Abyss", "Team Deathmatch", "loading_abyss"),
    ("td_dragonarena_p", "Dragon Arena", "Team Deathmatch", "loading_dragonsarena"),
    ("td_foremansrise_p", "Foreman's Rise", "Team Deathmatch", "loading_quarry_onslaught"),
    ("td_magistratesarchives_p", "Magistrate's Archives", "Team Deathmatch", "loading_archives"),
    ("td_snowfalljunction_p", "Snowfall Junction", "Team Deathmatch", "loading_icearena"),
    ("td_throne_noteeth_p", "Throne", "Team Deathmatch", "loading_throne"),
    ("td_throne_p", "Throne", "Team Deathmatch", "loading_throne"),
    ("td_tradedistrict_p", "Trade District", "Team Deathmatch", "loading_tradedistrict"),
    ("tmm_beach_p_v04", "Serpent Beach", "Siege", "loading_beach"),
    ("tmm_falls_p_v04", "Jaguar Falls", "Siege", "loading_temple"),
    ("tmm_p_beach_v02", "Serpent Beach", "Siege", "loading_beach"),
    ("tmm_p_isle_v02", "Frog Isle", "Siege", "loading_isle"),
    ("tmm_p_temple_v02", "Jaguar Falls", "Siege", "loading_temple"),
    ("tmo_falls_p_v04", "Jaguar Falls", "Onslaught", "loading_temple"),
    ("tom_p_v01", "Primal Court", "Onslaught", "loading_tropicalarena"),
    ("tpm_p_v01", "Hidden Temple", "Payload", "loading_payload_ruins"),
];

/// A map as players know it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapName {
    pub name: &'static str,
    pub mode: &'static str,
    pub picture: &'static str,
}

pub fn of(package: &str) -> Option<MapName> {
    let key = package.to_ascii_lowercase();
    let key = key.trim_end_matches(".upk");
    MAPS.iter().find(|m| m.0 == key).map(|&(_, name, mode, picture)| MapName { name, mode, picture })
}

#[cfg(test)]
mod tests {
    #[test]
    fn maps_by_package() {
        let m = super::of("SG_StoneKeep_V2_P.upk").unwrap();
        assert_eq!((m.name, m.mode, m.picture), ("Stone Keep", "Siege", "loading_stonekeep_night"));
        assert_eq!(super::of("KOTH_Pirate_v2_P").unwrap().mode, "King of the Hill");
        assert!(super::of("IAM_P_v01").is_none());
    }
}
