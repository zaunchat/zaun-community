//! The built-in `official` and `community` registries and their pinned keys.
//!
//! Both keys are compiled in, each with its key id: a key that does not match its id fails
//! [`BuiltinKeys::compiled`] (and the test below), so a copying mistake cannot ship. A host never
//! ships or accepts a made-up key. With the cargo feature `test-registry-keys` (never in release builds),
//! `ZAUN_HOST_TEST_REGISTRY_KEYS=<official .pub>,<community .pub>` replaces them, for
//! end-to-end tests of the Official and Community marks.

use zaun_registry::spec::{HttpsUrl, KeyId, RegistryKey};

// The test seam must never reach a release build, where an environment variable could replace
// the keys that decide Official and Community.
#[cfg(all(feature = "test-registry-keys", not(debug_assertions)))]
compile_error!(
    "the test-registry-keys feature replaces the built-in registry keys; it is for debug test builds only"
);

/// The official registry's catalog URL.
pub const OFFICIAL_URL: &str = "https://zaunchat.github.io/official-bots/catalog.json";
/// The community registry's catalog URL.
pub const COMMUNITY_URL: &str = "https://zaunchat.github.io/community-bots/catalog.json";

/// The official registry's public key, as in its `.pub` file.
const OFFICIAL_KEY: &str = "AcuU8mCgJwDkps_pM9hOyHGgKJVQq9M2zEwQMU4iP7DR3wzSgm2_CXdn9q8uKk3p7zMu7To9Ys3ykJ2kCvTtUM-8XbQteIEGhVTrdK-iTEMWwIc4f2CG8WkR3a1N5XXHiw2PutCZLR7FdksHwGLpBKZLb_jWuZq8tu7MaY-Nhv5gInsAbpvDxFPEE0_-BTt64BgwuuMbKFmbaylQ_ntayfoX0fYioVwUTwjJiqrZynzOY11j_7yyTcUa4945KUaannJhnO8FDY5W216gVmH_aw8omhTKnnF2eUrU5zeKoccof1Lc1Za8MjHvzzi4lqx8PSzn-sEyq86SUufWMVrrswSXiG92VObi7qb2IcdgLVn_wTGy88j4mulUT8Ip_uhdH99AblKDSEongFCE3_RzDdyGrl42Ti0Pwaoeg1BaJ1AMgfS4__QG28wozlFPq9tWgND1PUeTDgCuOoqACEfGFsxqBXlEvO8ovMTHa8MTgHv5RspEBg8K5oBV8-kaUSz3x8i1gBaaWhbW8xMLnCMeOdKvVCTZGdcTI3qa17tWF3TDLrQtqsCk7FKy0GLQGkF0_5WPXXZAcnTxcUeOAQUb-8dxi183JGSikvsS8Ismbi9ID7rYfZkSQFwPbutI29GG8s_hbN1O_iaQyieuJdefZaTvMlCuyN4n25R2XjcL0qq7Hlf7ntBMoEfnT9r9Hpvh-Up1pGwNsN0yGJkyAGWO7QdZdLjY3ccrJR_IGslPnhg5zTQQSFh987_xRazuLwmJZN76AaHMBoEDIMbVSq-Zvek7tGvtRfNU8QhtmbP8qPPPNavQhbS-c9H7e56n_z4WNlbI0dzNa0Y26F-AMXx6a7pcCrTLDHllJuR7TV4g79lik0SZzNMpED4iEvip9a1nxrOuYPEDmMmamU9-9c57tVIKzB09S6e9crxeWRfUsEsLEis108F3wL98QKzaS2dy27NrzndWejKOeDbOMvYaAJomS2ieVINH6B03vA9PDtwpuIjw6uvXiRlAvg_hFA7WGmnrST6tftIqFgAttQmtKxb33C1s-eA8L1pE0yyAQhuonCCNrelnq5Sv6YyM41g540j1Em7AfHh5PxfotXAV5J8VBqGjQkc4V5UXoyGKSQtmanYHzzHqEym707oXzIppu5ncRNPl7i790CdVpInAP5xkTEGfIXIiddHePJkFzcQGO2sp3K7GhxwBTDdG5FE9UMWSn5IAiqNPNP80P3ganSrzj5iIvHtRMhBzjkT6458qTZLZRpos_ptaRoREf-b3gwdZ7NuBThp59yH7fV8nZOjNWUvEC75touQhiasanFYWGEl6l-GOK4Sdmb3p5ESMqCfY9xZ2vYEmO3PKbPe9yk9ETvCZKBvwBknOBxAtSoAb9ruuCA17_QUi30IBKf1fRVL8T9o3hnQMD4DPymVDQTWdEcQvaHdi9NeLAwySOtm1NB9dz1Di9kt4NpH4NBy-VwX0g2m17A6r6l9ZM-AHyaDn8-FhMYXzwXR2il2okBIZC1SRc8lIIRZoOII3DvibJdtFWbTm45RN6psyzXDMmWaS3evDCERLu4JVaL9_MqtWgWKlTHlAiM12t43lVBTTwU7blrUauM791NvA-DUprJrOrUNAEyuLu-tpVUs52cXyiKKqY5MoOMu6_7B4PgAJ7CUt9gsVXEkiJopq0usEl_87xzMSBKtxxGeB7yU6XwnPDXnBSY5iemPiJxC4dAmtLnSWVzIZkvVloAdFiY_5FNnQZHIuWLfOWMkJP5Sr1ITmJv2ckNzKAR_mOZymSJL0wGfFhKN-T7EYpWjfoaVKA_eyogdpvtS3woFSitJk8bWGIrFNkCAeXidDWQQGNiCk7MRvC3h9iN38J9IsjHVyisZp8UHb85VIzUPsSbBE4r3cVH0qGpNEX4e1bXlYikTokQVKNSKiHmEvPtUliA0y97PZOZKpneBUOPwBBcnVjrIjlUbXYBCmmO5RHAt_c1Zs9gZlsIWe45wr1t3eWhYCxikFnXAitP_7JoLU2uzPn_S7hghMB0OKVO-2pnNFDi6CUlxSRVhjKS70lJ0VV34dtQdevlOHPadZ2GO_1mibkjlfhooPhhIfAhD_BU2YLKLjN-v6cKfnMtGHsUQd0mRUzsC0evHGP6lwTAt9YSST-0gwhX0IEVlj7m62ZdZTOvuiCuLrfU7zUxl6k6RWEioZm5-q_tZ-DgNZcRfqfbfZf52CRRHpEDxnmi1FTqvd9ZnMvxtGASRFXaYWB2C9HBeu1q5ZQLXfslipdx3ii-KijZO1_dpgO13cnG2j48khfqiojXw3_F3ch-vSv9Vxr0VHJ619yP-1uMGhTq-z49zPwTzWUybuyUzTXwLRVOt-QPD5VXN3Ay1swDFf0lWoReKjcX4EeIoON9c8DhcTZ4d1_OUGKb_WUn1Hp-sD-0e2nM0iYKaMfGaiT1SMRMkTGE0HGy_FfxWacV4MmSHTTbu-E_Je3Y1akMcT6fYib-4AmvlAkO0ftTNGDFhElS3Ia8c5TX4BLvD-q8cod3EVYrWEOSM8ofgKL_6LlLZqEVgUJrSTjuO1Awg-gtpWISBY7hGLMFeJUyT6MMLaRkL8ghJi8ib_57rM0xdxNsGxiox4Rsq3_hl699fKbWOJrWfF4BUf5Oo";
/// The official registry's key id.
const OFFICIAL_ID: &str = "r0HZNlURVtQ3xfQDMxfyzRtvLr8LrZz3ULRPxMoCjic";
/// The community registry's public key, as in its `.pub` file.
const COMMUNITY_KEY: &str = "ATD2oh-dE24iHm4Ko2YqH3I90zn8m4jK_72k5OFHUIKDnKOBt0BTJaZqxnBI5O3X25ZDjCphYBUX7lFGNGU4gkcyYviCI0HAPE_M484vvu-9uko7cS_aL1baALjEAmawwg0PBNlp8P5ebSZM3hOLLyFYEydUTVo5DU0XtuGJ2DW5RA8jOfEVPvigqmD2YxLq1bSvW1DbxxE1mI1-afa-Uf9uVS6ivkZroUFEexU2aTXb_lE-RD7XT-FBCqc0NWfBJ05AbYeII22OVqQLP7chekYI5A-JTQ-q-wMx5zu44kUrcYrNwdcOKA9o6nt5D9GjVywBcZaYn-5FSf3C88LypddHgzFekW8uxq2Wxd6vqhN8eZ8H7NqYgTtGh7cZ8zbHADYfuYVe5exDG_86kZlXOYKVwF-aAD4ij8cdCFJLLSMxYYb2IHbG1DFZQ7OQtQClGe29DL5cJG7vfUgxYwQILaEhsaKGJPsew4rCJ62Yc-tRwLaBxu1V4Js9tok9SoEjYhe74vpGPY3S64dBKBapSVTnpEouqqbREzJeA--TI2xxAJ2qQsXZXBJ5Hv-jM8R_Vh0PalM8ATiMUjnFudJJ6A6hb4yb4ztIpyJOfZ9pJi-12Yo9OVQEqQKmgO9GxSYU7ZKUht0MnEEcZNsDAuQ9EltPonhX37HexOwPBdhObrLYUOUbj-aa_eTvOgINcEJjwwmL_oxIxrzPO06NrrUAW2UtPPIwpdApEcQK3k4l8tSrc8wCOffxIwlstHMqZ35ah74Cvw8FluxEGCm8vGDRxxsl0I3IL5bVf0mwyIRhImT7qsxeAYErxRBuQkvnjvXMW4tXC2FJ-5bIWPx0J5fSI6Myayom-6sFIbbrUmgEiP7iUBDDVG5jV9kuWAvKf6ScS4Sce8O4ixLxXJUSac1kI5eGOFi0Aq-nudZBQqAtbyBRAGtDVwtG4XUodWnOixVUKXS9SEb0twAIfsCRFxYxSmW2HYPRfEnPSsPIg7VwL9uM-m6ZC2ZfSqoEBuvW9rZC-S6IYPuWVLVPXgBUQP7a2x0X62leq4nAudRdCpvFYh4-pr8MVbKiq4hkQe-_qA8tigqR3JSRqmZClAB8IgZ1jMO6ZjFfxYKeyU05D9cPO8klUUbZuac6Ha7Eo9Lr6D_C5JCTAp9SHM0BSoXxEdFGCsU34hKOFrtUfQXt3ze7ZL5aMDeP_ZgE_Scz_ImOKjF2r48WZIEwVJ0yO1cy_J3Xa0eIn6lsJzhjLb1W0QJQZCfq-EInc8NNFEfwMABqq9af5LOs3TGitQ6cSl081mLKnbtDY9bn4KrlDyYCwZq8nSMtNjcekuZFWz77PSVf_iupABl8FG2aDtL-IupA_c9zX7Y7dyC37UI1Hxt1cbEDSpSm62b0hY05LnYLZOOwickn_hc0RvQZzCrV9jnDwoA71Lv3y2_gFMAR78403-V2N4fHeKtaqVgI7fFJ6PEz7dAoclXYgL1rIQVZk7NwH9Or1oTS0lJied8jOSfQpAGpXP-XzJybwKS2R1FWIfBCElJX-XytqKHzojWMGZrFX_D-sl8kmxGgfIbafSCknwAKr7JQ_ztFN6Ut8i_1elrAQisyVrABL26USLS_N_edeGDzBUFo_mAoWFQwvpz2kPQv5g1141sLxqZ6SGcaU9Tyih7rOnyFrRN-KC3CrKbPRVqqoouKT0zj7z5BAzxKFT0nFcOyMCttTgdHah3c6QRp53WadgyAatMN7moe7rxWQwYiaJLLLip_pPtiLDZQ7jB-iHAJ1OWZmB5nFfqnfnj6E99x8BEmjLckCcNqQY2UqXUZsPuRH56BRWq38f2pouIYTAdfehYisV7iukFJHmNupODAPyvkW-ymzyyyd1MuD6OL3EeQQiHK0kOK_kg_YschXoOG-6q1PU3Yr3Ho0bSYp9qh0AaQG9_IeHUHmKUHIPMsoaHMrRXN2vY-S-hL7k50s8VZh7yAwHkAShhTeS0fWUqUh9CXojMTpaoN38O3k_F91sK8kELAzCvdSqaAUgemQTdnWO4sWpw3LuygwZj6rSN6mcAQwgdNNx8Al9bwGbHyzTZ9buEJlregiFiT7lqJraB_-2_guWedljKE49d-EqOPhRGwRG65uk0UfQv8r7tQ26cagn7yTgBkCkV9rSbe2s-EibC0tyMQOKwQCcj1oEy35jp5NPkz0TsTqSCblVaqATzVT6GsjieCFbWzZ_Pp1EvIkvR63g1sdnZdbmS8kX9wCTHuQtvzsZktBZO_VGw_SuMjlXSRjxcrV50MHE0Af0RtpVQrcYbUDuTp83yY2C3Dlyh6aipJUBnxnxLZgk6Q8p12RO3P4k-7ENC6zsSFdVwm2RtzFBHk5Kd16zlxH7XPjBseiQfRB__8lJE7exzy8SazqcOPnG7EKFdSuCeoU-BScuacMkgcgtLfpKWAt7AgWjEciUBCpnFehgqrtkJsbdhcJN11kWxTgu0YbWYDFF7ljihGU6D2oBal3dO9r5fv1jrTOib5HkmBUvb1HYqdnpfOjlYykEzrjDRJLnfGVh7JHMixRV625D4T2RKwOLA62BOONP09BQ5ModCdiCR_Fj5d8jttUO4PAmlS4gwi8UyHbNEyruU0ilYQ9QgCUiQNdcsQ7kFf1PAWV7o8bCuaKOc";
/// The community registry's key id.
const COMMUNITY_ID: &str = "iGJKDGbKvT6pEt0AzLh9MNJtKULj1ssRD2CZlS0wHLk";

/// The test variable naming the official and community `.pub` files.
pub const TEST_KEYS_VAR: &str = "ZAUN_HOST_TEST_REGISTRY_KEYS";

/// The keys built into this host for the official and community registries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuiltinKeys {
    /// The official registry key; `None` when not configured (tests).
    pub official: Option<RegistryKey>,
    /// The community registry key; `None` when not configured (tests).
    pub community: Option<RegistryKey>,
}

impl BuiltinKeys {
    /// The keys compiled into this build. With the `test-registry-keys` feature, the test
    /// variable may replace them; the second value is a warning for the log when it did.
    ///
    /// # Errors
    /// A compiled key that does not parse or does not match its id; with the feature, a
    /// variable whose files cannot be read as registry `.pub` files.
    pub fn compiled() -> Result<(Self, Option<String>), String> {
        #[cfg(feature = "test-registry-keys")]
        if let Ok(paths) = std::env::var(TEST_KEYS_VAR) {
            return test_keys(&paths).map(|k| {
                let warn = format!(
                    "{TEST_KEYS_VAR} replaces the built-in registry keys: a test build, never for real use"
                );
                (k, Some(warn))
            });
        }
        let keys = Self {
            official: Some(pinned(OFFICIAL_KEY, OFFICIAL_ID)?),
            community: Some(pinned(COMMUNITY_KEY, COMMUNITY_ID)?),
        };
        Ok((keys, None))
    }

    /// The official key's id.
    #[must_use]
    pub fn official_id(&self) -> Option<KeyId> {
        self.official.as_ref().map(RegistryKey::id)
    }

    /// The community key's id.
    #[must_use]
    pub fn community_id(&self) -> Option<KeyId> {
        self.community.as_ref().map(RegistryKey::id)
    }
}

/// A compiled-in key, checked against its id.
fn pinned(key: &str, id: &str) -> Result<RegistryKey, String> {
    let parsed: RegistryKey = serde_json::from_value(serde_json::Value::String(key.to_owned()))
        .map_err(|e| format!("a built-in registry key does not parse: {e}"))?;
    if parsed.id().to_string() != id {
        return Err(format!(
            "a built-in registry key does not match its id {id}"
        ));
    }
    Ok(parsed)
}

/// Reads `<official .pub>,<community .pub>`; an empty side stays a placeholder.
#[cfg(feature = "test-registry-keys")]
pub(super) fn test_keys(paths: &str) -> Result<BuiltinKeys, String> {
    use zaun_registry::keys::{KeyKind, PublicKeyFile};
    let read = |p: &str| -> Result<Option<RegistryKey>, String> {
        if p.trim().is_empty() {
            return Ok(None);
        }
        PublicKeyFile::read(std::path::Path::new(p.trim()))
            .and_then(|f| f.expect_kind(KeyKind::Registry))
            .map(|f| Some(RegistryKey(f.key)))
            .map_err(|d| format!("{TEST_KEYS_VAR}: {}", d.message))
    };
    let (official, community) = paths.split_once(',').unwrap_or((paths, ""));
    Ok(BuiltinKeys {
        official: read(official)?,
        community: read(community)?,
    })
}

/// The URL of a built-in registry.
pub(super) fn url(name: &str) -> Option<HttpsUrl> {
    let text = match name {
        "official" => OFFICIAL_URL,
        "community" => COMMUNITY_URL,
        _ => return None,
    };
    HttpsUrl::try_from(text.to_owned()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_keys_parse_match_their_ids_and_differ() {
        let official = pinned(OFFICIAL_KEY, OFFICIAL_ID).expect("official key");
        let community = pinned(COMMUNITY_KEY, COMMUNITY_ID).expect("community key");
        assert_ne!(official.id(), community.id());
        assert!(pinned(OFFICIAL_KEY, COMMUNITY_ID).is_err());
    }
}
