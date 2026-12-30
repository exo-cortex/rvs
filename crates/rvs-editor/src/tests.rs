use rvs_tree_nav::Tree;
use serde_json::json;

use super::*;

fn editor() -> Editor {
    let doc: PresetDoc = serde_json::from_value(json!({
        "clear_every_frame": true,
        "nodes": [
            { "effect": "meta/effect-list", "config": { "input_blend": "Ignore", "output_blend": "Replace" },
              "children": [ { "effect": "trans/blur", "config": {} } ] },
            { "effect": "trans/convolution",
              "config": { "wrap": false, "bias": 0, "scale": 1,
                          "kernel": (0..49).map(|i| i64::from(i == 24)).collect::<Vec<_>>() } },
            { "effect": "render/superscope", "config": { "init": "n=100;\nt=0;", "point": "x=i" } },
            { "effect": "render/video", "config": { "legacy_payload": [1, 2] } },
        ]
    }))
    .unwrap();
    Editor::from_doc(doc, None)
}

fn item<'t>(t: &'t Tree<Key, Item>, key: &Key) -> &'t Item {
    &t.node(t.find(key).unwrap()).item
}

#[test]
fn builds_tree() {
    let e = editor();
    let t = e.tree();
    let top: Vec<_> = t
        .children(Tree::<Key, Item>::ROOT)
        .iter()
        .map(|&c| t.node(c).key.clone())
        .collect();
    assert_eq!(top[0], Key::Settings(vec![]));
    assert_eq!(top.len(), 5);
    // Effect List: settings branch first, then children
    let list = t.find(&Key::Effect(vec![0])).unwrap();
    assert_eq!(t.node(t.children(list)[0]).key, Key::Settings(vec![0]));
    assert_eq!(t.node(t.children(list)[1]).key, Key::Effect(vec![0, 0]));
    // kernel is an enterable 7x7 grid
    let k = t.find(&Key::Param(vec![1], "kernel")).expect("kernel item");
    assert!(t.node(k).enterable);
    assert_eq!(t.node(k).height, 8);
    // code items are tall, their parent spaces them out
    let init = t.find(&Key::Param(vec![2], "init")).unwrap();
    assert_eq!(t.node(init).height, 3);
    assert_eq!(t.node(t.find(&Key::Effect(vec![2])).unwrap()).child_gap, 1);
    // unported: missing, no children
    match item(&t, &Key::Effect(vec![3])) {
        Item::Effect(e) => assert!(e.missing),
        other => panic!("{other:?}"),
    }
}

#[test]
fn edits() {
    let mut e = editor();
    e.toggle(&Key::Effect(vec![0, 0])).unwrap();
    assert!(!e.node(&[0, 0]).unwrap().enabled);
    e.toggle(&Key::Param(vec![], "clear_every_frame")).unwrap();
    assert!(!e.doc.clear_every_frame);
    e.cycle(&Key::Param(vec![0], "output_blend"), true).unwrap();
    assert_eq!(e.value(&[0], "output_blend"), Some(json!("50/50")));
    e.cycle(&Key::Param(vec![0], "input_blend"), false).unwrap();
    assert_eq!(e.value(&[0], "input_blend"), Some(json!("Minimum")));
    e.step(&Key::Param(vec![1], "bias"), -10).unwrap();
    assert_eq!(e.value(&[1], "bias"), Some(json!(-10)));
    e.step_cell(&Key::Param(vec![1], "kernel"), 24, 4).unwrap();
    assert_eq!(e.value(&[1], "kernel").unwrap()[24], json!(5));
    let k = Key::Param(vec![2], "point");
    assert_eq!(e.text(&k).as_deref(), Some("x=i"));
    e.set_text(&k, "x=i*2".into()).unwrap();
    assert_eq!(e.value(&[2], "point"), Some(json!("x=i*2")));
    assert!(e.toggle(&Key::Param(vec![1], "bias")).is_err());
    assert!(e.dirty);
}
