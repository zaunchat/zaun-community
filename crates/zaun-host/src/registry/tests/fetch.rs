//! Registries over the network, under the registry download rules (scripted fetcher).

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use serde_json::json;
use zaun_registry::fetch::{MockFetch, MockReply};

use super::super::resolve::{self, Want};
use super::super::test_kit::{Fixed, NOW, Reg, config, package};
use super::super::{BuiltinKeys, Registries, RegistryClient};
use super::tmp;

const APP: &str = "org.acme.ping";
const PRIVATE: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7));

fn served(
    name: &str,
    private: bool,
    fetch: impl FnOnce(MockFetch, &Reg, &[u8]) -> MockFetch,
) -> RegistryClient {
    let root = tmp(name);
    let reg = Reg::new(&root, "acme");
    let bot = reg.bot(APP, &[("1.0.0", json!({}))]);
    let (cat, sig) = reg.publish(std::slice::from_ref(&bot), NOW, NOW, &json!({}));
    let mut cfg = config(&[&reg]);
    cfg.registries[0].mirror_dir = None;
    cfg.registries[0].private = private;
    let pkg_url =
        format!("https://github.com/acme/bots/releases/download/{APP}%401.0.0/{APP}-1.0.0.zbot");
    let base = MockFetch::new()
        .reply("https://acme.example/catalog.json", MockReply::Body(cat))
        .reply(
            "https://acme.example/catalog.json.sig",
            MockReply::Body(sig.into_bytes()),
        )
        .reply(
            &pkg_url,
            MockReply::Redirect("https://objects.githubusercontent.com/p".into()),
        );
    let fetch = fetch(base, &reg, &bot.releases[0].1);
    RegistryClient::new(
        Registries::new(&cfg, BuiltinKeys::default()),
        Arc::new(fetch),
        &root.join("seen.json"),
        Arc::new(Fixed(NOW)),
    )
}

fn want() -> Want {
    Want {
        app_id: APP.into(),
        ..Want::default()
    }
}

#[test]
fn a_registry_over_https_installs_through_allowed_redirects() {
    let c = served("fetch-ok", false, |f, _, pkg| {
        f.reply(
            "https://objects.githubusercontent.com/p",
            MockReply::Body(pkg.to_vec()),
        )
    });
    assert_eq!(
        resolve::install(&c, &want(), None)
            .unwrap()
            .release
            .version
            .as_str(),
        "1.0.0"
    );
}

#[test]
fn private_addresses_and_foreign_redirects_are_refused() {
    let c = served("fetch-private", false, |f, _, _| {
        f.resolve_to("acme.example", &[PRIVATE])
    });
    let e = resolve::install(&c, &want(), None).unwrap_err();
    assert!(e.contains("not a public address"), "{e}");
    // A private registry may use its own network.
    let c = served("fetch-private-ok", true, |f, _, pkg| {
        f.resolve_to("acme.example", &[PRIVATE]).reply(
            "https://objects.githubusercontent.com/p",
            MockReply::Body(pkg.to_vec()),
        )
    });
    assert!(resolve::install(&c, &want(), None).is_ok());
    // ...but only on its own catalog host: a package host it names elsewhere must be public.
    let c = served("fetch-private-pkg", true, |f, _, pkg| {
        f.resolve_to("github.com", &[PRIVATE]).reply(
            "https://objects.githubusercontent.com/p",
            MockReply::Body(pkg.to_vec()),
        )
    });
    let e = resolve::install(&c, &want(), None).unwrap_err();
    assert!(e.contains("github.com resolves to 10.0.0.7"), "{e}");
    // The package host redirects somewhere the catalog does not allow.
    let c = served("fetch-redirect", false, |f, _, _| {
        f.reply(
            "https://objects.githubusercontent.com/p",
            MockReply::Redirect("https://evil.example/p".into()),
        )
    });
    let e = resolve::install(&c, &want(), None).unwrap_err();
    assert!(
        e.contains("evil.example is not one of the allowed hosts"),
        "{e}"
    );
}

/// A private registry that hosts its own packages on its catalog host, as zreg builds one:
/// artifact host `acme.example`, and a redirect host that must differ from it.
fn self_hosted(name: &str, private: bool, redirect_to: Option<&str>) -> RegistryClient {
    let root = tmp(name);
    let reg = Reg::new(&root, "acme");
    let mut bot = reg.bot(APP, &[("1.0.0", json!({}))]);
    let url = format!("https://acme.example/packages/{APP}-1.0.0.zbot");
    bot.releases[0].0["url"] = json!(url);
    let pkg = bot.releases[0].1.clone();
    let registry = json!({"registry": {"id": reg.key.id().to_string(), "name": "Acme bots",
        "profile": "official", "catalog_url": "https://acme.example/catalog.json",
        "artifact_hosts": ["acme.example"], "redirect_hosts": ["objects.githubusercontent.com"]}});
    let (cat, sig) = reg.publish(std::slice::from_ref(&bot), NOW, NOW, &registry);
    let mut cfg = config(&[&reg]);
    cfg.registries[0].mirror_dir = None;
    cfg.registries[0].private = private;
    let mut f = MockFetch::new()
        .resolve_to("acme.example", &[PRIVATE])
        .reply("https://acme.example/catalog.json", MockReply::Body(cat))
        .reply(
            "https://acme.example/catalog.json.sig",
            MockReply::Body(sig.into_bytes()),
        );
    f = match redirect_to {
        Some(to) => f
            .reply(&url, MockReply::Redirect(to.to_owned()))
            .reply(to, MockReply::Body(pkg)),
        None => f.reply(&url, MockReply::Body(pkg)),
    };
    RegistryClient::new(
        Registries::new(&cfg, BuiltinKeys::default()),
        Arc::new(f),
        &root.join("seen.json"),
        Arc::new(Fixed(NOW)),
    )
}

#[test]
fn a_private_registry_installs_packages_from_its_own_host() {
    // Regression: every artifact AND redirect host had to be the catalog host, but a
    // registry's redirect hosts can never include an artifact host, so `private = true`
    // never let a package through.
    let c = self_hosted("fetch-private-self", true, None);
    assert!(resolve::install(&c, &want(), None).is_ok());
    // Not private: the private address is refused.
    let c = self_hosted("fetch-private-self-off", false, None);
    let e = resolve::install(&c, &want(), None).unwrap_err();
    assert!(e.contains("not a public address"), "{e}");
    // Private addresses allowed means no redirect off the catalog host, not even to a
    // redirect host the catalog lists.
    let to = "https://objects.githubusercontent.com/p";
    let c = self_hosted("fetch-private-self-redirect", true, Some(to));
    let e = resolve::install(&c, &want(), None).unwrap_err();
    assert!(
        e.contains("objects.githubusercontent.com is not one of the allowed hosts"),
        "{e}"
    );
}

#[test]
fn a_bare_url_follows_the_same_rules() {
    let pkg = package(
        APP,
        "1.0.0",
        &zaun_community_protocol::crypto::SecretKey::generate().unwrap(),
        json!({}),
    );
    let p = pkg.clone();
    let c = served("fetch-url", false, move |f, _, _| {
        f.reply(
            "https://example.org/ping.zbot",
            MockReply::Redirect("https://release-assets.githubusercontent.com/x".into()),
        )
        .reply(
            "https://release-assets.githubusercontent.com/x",
            MockReply::Body(p),
        )
        .reply(
            "https://example.org/bad.zbot",
            MockReply::Redirect("https://evil.example/x".into()),
        )
        .resolve_to("lan.example", &[PRIVATE])
    });
    assert_eq!(c.url_package("https://example.org/ping.zbot").unwrap(), pkg);
    assert!(
        c.url_package("https://example.org/bad.zbot")
            .unwrap_err()
            .contains("evil.example")
    );
    assert!(
        c.url_package("https://lan.example/p.zbot")
            .unwrap_err()
            .contains("not a public address")
    );
    assert!(c.url_package("https://127.0.0.1/p.zbot").is_err());
}

#[test]
fn through_a_proxy_the_address_check_is_left_to_the_proxy() {
    // The proxy resolves names; nothing is looked up or checked locally (the library's
    // `Fetch::via_proxy`; the mock fails any lookup made through a proxy).
    let c = served("fetch-proxied", false, |f, _, pkg| {
        f.through_proxy()
            .resolve_to("acme.example", &[PRIVATE])
            .reply(
                "https://objects.githubusercontent.com/p",
                MockReply::Body(pkg.to_vec()),
            )
    });
    assert!(resolve::install(&c, &want(), None).is_ok());
    // The host lists still apply.
    let c = served("fetch-proxied-redirect", false, |f, _, _| {
        f.through_proxy().reply(
            "https://objects.githubusercontent.com/p",
            MockReply::Redirect("https://evil.example/p".into()),
        )
    });
    assert!(resolve::install(&c, &want(), None).is_err());
}

#[test]
fn a_proxied_network_client_looks_up_no_name_locally() {
    // `registry.invalid` resolves nowhere; through the proxy the fetch must fail at the
    // proxy (nothing listens on port 9), never at a local lookup.
    let root = tmp("fetch-socks");
    let reg = Reg::new(&root, "acme");
    let mut cfg = config(&[&reg]);
    cfg.registries[0].mirror_dir = None;
    cfg.registries[0].url = "https://registry.invalid/catalog.json"
        .to_owned()
        .try_into()
        .unwrap();
    let c = super::super::network_client(
        Registries::new(&cfg, BuiltinKeys::default()),
        Some("socks5h://127.0.0.1:9"),
        &root.join("seen.json"),
        Arc::new(Fixed(NOW)),
    );
    let e = c.catalog(&c.registries.list()[0]).unwrap_err();
    assert!(
        !e.contains("does not resolve") && !e.contains("not a public address"),
        "{e}"
    );
    // It failed connecting to the proxy (nothing listens there).
    assert!(e.contains("E-FETCH"), "{e}");
}
