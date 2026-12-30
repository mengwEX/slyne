//! Render a product story to stdout without accessing a real profile or starting a worker.
use super::*;
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use std::io::Write;

pub fn present() -> Result<()> {
    let mut args = std::env::args().skip(2);
    let page = args.next().unwrap_or_else(|| "apps".into());
    let (w, h) = if args.next().as_deref() == Some("compact") {
        (940, 590)
    } else {
        (1080, 720)
    };
    let mut s = State::default();
    let app = App::new(AppSpec::new(
        "Slyne",
        (w as f32, h as f32),
        State::default,
        ui::view,
    ));
    s.app = Some(app.handle());
    s.profile.providers.push(Provider {
        name: "North".into(),
        quota: Some(subscription::Quota {
            upload: Some(3 << 30),
            download: Some(39 << 30),
            total: Some(100 << 30),
            expire: Some(1824508800),
        }),
        refreshed: 1797721200,
        default: Some("Tokyo 01".into()),
        selectors: [("日常".to_string(), "Singapore 02".to_string())].into(),
        labels: vec![
            "Tokyo 01".into(),
            "Singapore 02".into(),
            "Frankfurt 03".into(),
        ],
        ..Default::default()
    });
    s.profile.sets.push(RuleSet {
        name: "浏览器".into(),
        proxy: vec!["example.com".into()],
        direct: vec!["example.org".into()],
        fallback: "direct".into(),
        ..Default::default()
    });
    for name in ["Studio", "Browser", "Terminal", "WSL"] {
        s.profile.apps.push(AppRule {
            name: name.into(),
            provider: "North".into(),
            enabled: name != "Terminal",
            path: if name == "WSL" {
                String::new()
            } else {
                format!(r"C:\Apps\{name}.exe")
            },
            wsl_distribution: (name == "WSL").then(|| "*".to_owned()),
            rule_set: (name == "Browser").then(|| "浏览器".to_owned()),
            selector: matches!(name, "Browser" | "Studio").then(|| "日常".to_owned()),
            ..Default::default()
        });
    }
    s.base_port = TextEdit::new("17891");
    match page.as_str() {
        "apps" | "sources" => {
            s.ready = true;
            s.traffic = Some(engine::Traffic {
                down: 4831912,
                up: 238120,
                sent: 39192834,
                received: 492874346,
            });
            if page == "sources" {
                s.page = Page::Sources;
            }
        }
        "empty" => s.profile = Profile::default(),
        "nodes" => {
            s.page = Page::Nodes;
            s.nodes.selector = Some("日常".into());
            s.nodes.results.insert(0, Some(138));
            s.nodes.results.insert(1, Some(82));
            s.nodes.results.insert(2, None);
        }
        "rules" => s.page = Page::Rules,
        "settings" => s.page = Page::Setup,
        "edit" => s.edit_app(1),
        "source" => {
            s.page = Page::Sources;
            s.edit_source(None);
        }
        _ => anyhow::bail!("可预览 apps、empty、edit、nodes、rules、sources、source、settings"),
    }
    let gpu = Gpu::headless();
    let mut rt = rune::Runtime::new(
        s,
        ui::view,
        (w as f32, h as f32),
        rune::Env::new(false, 1.0),
    );
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, w, h);
    rt.frame(0.);
    renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
    let rgba = target.read(&gpu.device);
    let png =
        rune_codecs::png::encode_rgba8(w, h, &rgba).map_err(|_| anyhow::anyhow!("无法生成预览"))?;
    std::io::stdout().lock().write_all(&png)?;
    Ok(())
}
