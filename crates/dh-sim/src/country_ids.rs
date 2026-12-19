//! The game's numeric country IDs (`docs/spec/diplomacy.md` §0.2,
//! `docs/spec/revolt.md` §5): the order of the tags in the game's built-in
//! country table. IDs 1–163 are the ones the game's own modding
//! documentation lists (`Modding documentation/event IDS.csv`, section
//! `countryid`); 164 is `MIN`, 165 onwards the spare tags (`U00`…), and 343
//! the rebels. A country's ID decides, for example, on which days its
//! revolt rolls fall and in which order countries are processed.

/// Tags by ID from 1, separated by spaces.
const TAGS: &str = "\
ENG FRA GER HOL POR ITA SOV SPA SWE TUR JAP CHI POL NOR BEL DEN SCH CUB GRE BUL \
YUG HUN ROM AUS CZE IRE EST LAT LIT FIN PER AFG BRA ARG MEX COL VEN PRU ECU URU \
PAR BOL CHL NZL CAN AST VIC MAN USA ETH IND SPR CHC KOR INO CRO SLO ALB SIA SAU \
MON GUA COS NIC DOM PHI BHU BRU EGY SAL HAI HON ICL IRQ JOR LEB LIB LUX MTN NEP \
OMN PAN SAR SER SIK SAF SYR TAN TIB YEM ALG ARM AZB BUR BLR GEO IDC KAZ KYG LBY \
MLY MOR PAL RUS SIB SLV TAJ TUN TRK UKR UZB ANG ARA BEN BOS CAL CAM CGX CMB CON \
CSA CSX CXB CYN CYP DDR DFR EAF EQA EUS FLA GAB GLD GUI GUY ISR KUR LAO MAD MAL \
MEN MOZ NAM NIG OTT PAK PRI PRK QUE RHO RSI SCA SCO SIE SOM SUD TEX TRA VIE WLL \
ALS AXI ALI MIN U00 U01 U02 U03 U04 U05 U06 U07 U08 U09 U10 U11 U12 U13 U14 U15 \
U16 U17 U18 U19 U20 U21 U22 U23 U24 U25 U26 U27 U28 U29 U30 U31 U32 U33 U34 U35 \
U36 U37 U38 U39 U40 U41 U42 U43 U44 U45 U46 U47 U48 U49 U50 U51 U52 U53 U54 U55 \
U56 U57 U58 U59 U60 U61 U62 U63 U64 U65 U66 U67 U68 U69 U70 U71 U72 U73 U74 U75 \
U76 U77 U78 U79 U80 U81 U82 U83 U84 U85 U86 U87 U88 U89 U90 U91 U92 U93 U94 U95 \
U96 U97 U98 U99 UA0 UA1 UA2 UA3 UA4 UA5 UA6 UA7 UA8 UA9 UB0 UB1 UB2 UB3 UB4 UB5 \
UB6 UB7 UB8 UB9 UC0 UC1 UC2 UC3 UC4 UC5 UC6 UC7 UC8 UC9 UD0 UD1 UD2 UD3 UD4 UD5 \
UD6 UD7 UD8 UD9 UE0 UE1 UE2 UE3 UE4 UE5 UE6 UE7 UE8 UE9 UF0 UF1 UF2 UF3 UF4 UF5 \
UF6 UF7 UF8 UF9 USN UAU UCH UBO UTC UGS UCS UIC UPR UER UTO UIR UTL UPS UES URO \
UAP UPE REB";

/// The game's ID of `tag` (case-insensitive), if it is in the table.
pub fn game_country_id(tag: &str) -> Option<u32> {
    TAGS.split_ascii_whitespace()
        .position(|t| t.eq_ignore_ascii_case(tag))
        .map(|i| i as u32 + 1)
}

/// The tag with game ID `id`.
pub fn game_country_tag(id: u32) -> Option<&'static str> {
    TAGS.split_ascii_whitespace()
        .nth(id.checked_sub(1)? as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_ids() {
        assert_eq!(game_country_id("ENG"), Some(1));
        assert_eq!(game_country_id("ger"), Some(3));
        assert_eq!(game_country_id("SPR"), Some(52));
        assert_eq!(game_country_id("MIN"), Some(164));
        assert_eq!(game_country_id("REB"), Some(343));
        assert_eq!(game_country_tag(343), Some("REB"));
        assert_eq!(game_country_id("XXX"), None);
        assert_eq!(TAGS.split_ascii_whitespace().count(), 343);
    }
}
