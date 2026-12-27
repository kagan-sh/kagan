use kg_domain::ThreadId;
use kg_kit::base::text::markdown_ast;

use super::*;

fn claim(source: &str) -> Option<MarkdownNode> {
    let root = markdown::to_mdast(source, &markdown::ParseOptions::gfm()).expect("a document");
    let markdown_ast::Node::Root(root) = root else {
        panic!("a root");
    };
    let code = root
        .children
        .iter()
        .find(|node| matches!(node, markdown_ast::Node::Code(_)))
        .expect("a fenced block");
    Fence::claim(code, source, 0, &ThreadId("thr_test".into()), 7)
}

fn render(source: &str) -> Result<Rendered, String> {
    render_with_theme(source, &mermaid_svg::Theme::dark())
}

fn svg_text(rendered: &Rendered) -> String {
    String::from_utf8_lossy(&rendered.image.bytes).into_owned()
}

#[test]
fn a_mermaid_fence_becomes_one_diagram() {
    let body = "flowchart LR\n    A --> B";
    let source = format!("before\n\n```mermaid\n{body}\n```\n\nafter");
    let node = claim(&source).expect("one diagram");
    let fence = node.data::<Fence>().expect("a fence");
    assert_eq!(node.name(), NAME);
    assert_eq!(node.accessibility_name(), "Mermaid diagram");
    assert_eq!(node.as_text(), body);
    assert_eq!(fence.body.as_deref(), Some(body));
    assert_eq!(fence.bytes, body.len());
    assert_eq!(fence.message, 7);
    assert_eq!(fence.offset, source.find("```mermaid").expect("the fence"));
}

#[test]
fn a_mermaid_fence_matches_case_and_ignores_other_fences() {
    assert!(claim("```Mermaid\nflowchart LR\n    A --> B\n```").is_some());
    assert!(claim("```MERMAID\nflowchart LR\n    A --> B\n```").is_some());
    assert!(claim("```mermaid   \nflowchart LR\n    A --> B\n```").is_some());
    assert!(claim("```mermaid title\nflowchart LR\n    A --> B\n```").is_none());
    assert!(claim("```rust\nlet x = 1;\n```").is_none());
    assert!(claim("```prototype\n<p>hi</p>\n```").is_none());
    assert!(
        claim("```mermaid\nflowchart LR\n    A --> B").is_none(),
        "a fence still streaming is a code block"
    );
    assert!(
        claim("~~~mermaid\nflowchart LR\n    A --> B\n~~~").is_some(),
        "tilde fences close the same way"
    );
}

#[test]
fn a_mermaid_fence_over_the_cap_stays_source() {
    let body = "x".repeat(fixed::PROTOTYPE_BYTES + 1);
    let source = format!("```mermaid\n{body}\n```");
    let node = claim(&source).expect("one diagram");
    let fence = node.data::<Fence>().expect("a fence");
    assert_eq!(fence.bytes, fixed::PROTOTYPE_BYTES + 1);
    assert!(fence.body.is_none());
    assert_eq!(node.as_text(), body);
    assert_eq!(
        OVER_LIMIT,
        "This Mermaid diagram is over the 64 KB limit, so it stays as text."
    );
}

#[test]
fn real_world_diagrams_render_to_svg() {
    let cases = [
        (
            "flowchart LR with subgraph, breaks and style",
            concat!(
                "flowchart LR\n",
                "    subgraph Input [Input stage<br/>with label]\n",
                "        A[Read<br/>source] --> B{Valid?}\n",
                "    end\n",
                "    B -->|yes| C[(Store)]\n",
                "    B -->|no| D[Report<br/>error]\n",
                "    style A fill:#f9f,stroke:#333,stroke-width:2px\n",
                "    style B fill:#bbf,stroke:#00f\n",
            ),
        ),
        (
            "sequenceDiagram",
            concat!(
                "sequenceDiagram\n",
                "    participant U as User<br/>client\n",
                "    participant A as API\n",
                "    U->>A: Request\n",
                "    A-->>U: Response\n",
                "    Note over U,A: done\n",
            ),
        ),
        (
            "stateDiagram-v2",
            concat!(
                "stateDiagram-v2\n",
                "    [*] --> Idle\n",
                "    Idle --> Running : start\n",
                "    Running --> Idle : stop\n",
                "    state choose <<choice>>\n",
                "    Idle --> choose\n",
                "    choose --> [*]\n",
            ),
        ),
        (
            "classDiagram",
            concat!(
                "classDiagram\n",
                "    class Animal {\n",
                "        +String name\n",
                "        +eat()\n",
                "    }\n",
                "    class Dog {\n",
                "        +bark()\n",
                "    }\n",
                "    Animal <|-- Dog\n",
            ),
        ),
        (
            "erDiagram",
            concat!(
                "erDiagram\n",
                "    CUSTOMER ||--o{ ORDER : places\n",
                "    CUSTOMER {\n",
                "        string name PK\n",
                "    }\n",
                "    ORDER {\n",
                "        int id PK\n",
                "    }\n",
            ),
        ),
    ];
    for (name, source) in cases {
        let rendered = render(source).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(rendered.width > 0., "{name}: width {}", rendered.width);
        assert!(rendered.height > 0., "{name}: height {}", rendered.height);
        assert_eq!(rendered.image.format, ImageFormat::Svg, "{name}");
        let svg = svg_text(&rendered);
        assert!(svg.starts_with("<svg"), "{name}: {svg}");
        assert!(svg.ends_with("</svg>"), "{name}: {svg}");
    }
    let flowchart = svg_text(&render(cases[0].1).expect("flowchart"));
    assert!(flowchart.contains("#f9f"), "{flowchart}");
    assert!(flowchart.contains("#333"), "{flowchart}");
}

#[test]
fn natural_size_comes_from_view_box_or_attributes() {
    assert_eq!(
        svg_size("<svg viewBox=\"0 0 640 480\"></svg>"),
        Some((640., 480.))
    );
    assert_eq!(
        svg_size("<svg width=\"300\" height=\"150\"></svg>"),
        Some((300., 150.))
    );
    assert_eq!(
        svg_size("<svg width=\"300px\" height=\"150px\"></svg>"),
        Some((300., 150.))
    );
    assert_eq!(
        svg_size("<svg width=\"10\" height=\"20\" viewBox=\"0 0 640 480\"></svg>"),
        Some((640., 480.))
    );
    assert_eq!(
        svg_size("<svg width=\"100%\" viewBox=\"0 0 10.5 20\"></svg>"),
        Some((10.5, 20.))
    );
    assert_eq!(svg_size("<svg width=\"100%\"></svg>"), None);
    assert_eq!(svg_size("not svg"), None);
}

#[test]
fn invalid_mermaid_falls_back_without_panicking() {
    let theme = mermaid_svg::Theme::dark();
    assert!(
        render_with_theme("notADiagram\n", &theme).is_err(),
        "an unknown diagram is a render error"
    );
    let mut cache = MermaidCache::default();
    let key = DiagramKey::of("notADiagram\n", true);
    let first = cache.lookup(key, || render_with_theme("notADiagram\n", &theme));
    assert!(first.is_err());
    let second = cache.lookup(key, || panic!("a failed render is cached"));
    assert!(second.is_err());
    assert_eq!(FAILED, "Could not render Mermaid diagram");
}

#[test]
fn cache_reuses_one_image_and_evicts_past_capacity() {
    let mut cache = MermaidCache::default();
    let source = "flowchart LR\n    A --> B";
    let key = DiagramKey::of(source, true);
    let first = cache
        .lookup(key, || render(source))
        .expect("a rendered diagram");
    let second = cache
        .lookup(key, || panic!("a cached diagram is not rendered twice"))
        .expect("the cached diagram");
    assert!(
        Arc::ptr_eq(&first.image, &second.image),
        "the same image is reused"
    );
    assert_eq!(first.width, second.width);
    assert_eq!(first.height, second.height);
    assert_ne!(
        DiagramKey::of(source, true),
        DiagramKey::of(source, false),
        "light and dark are cached apart"
    );

    let make = |width: f32, height: f32| Rendered {
        image: Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            b"<svg viewBox=\"0 0 10 10\"></svg>".to_vec(),
        )),
        width,
        height,
    };
    for index in 0..fixed::MERMAID_CACHE + 2 {
        let other = DiagramKey::of(&format!("diagram-{index}"), false);
        cache
            .lookup(other, || Ok(make(10., 10.)))
            .expect("a rendered diagram");
    }
    assert_eq!(cache.entries.len(), fixed::MERMAID_CACHE);
    assert!(
        !cache.entries.contains_key(&key),
        "the oldest entry is evicted"
    );
    let newest = DiagramKey::of(&format!("diagram-{}", fixed::MERMAID_CACHE + 1), false);
    assert!(cache.entries.contains_key(&newest));
}
