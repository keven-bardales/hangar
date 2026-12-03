//! The `hangar` fences of an answer drawn as components, through iced's headless simulator:
//! each type shows its words instead of the JSON, a fence that cannot be read stays code, and
//! ordinary code blocks are drawn as before.

use super::chat::ChatMsg;
use super::ui_tests::{run, ui};
use super::ui_tests_chat::{Scratch, answered, chatting, said};
use super::*;

/// Session `a` showing one answer, unfolded so a long one shows whole.
fn answer(text: &str) -> (App, Scratch) {
    let (mut app, scratch) = chatting(&[said("¿cómo va?"), answered(text)]);
    let turn = app.chats["a"].main.turns[1].id;
    app.chats.get_mut("a").expect("chatting").main.unfolded.insert(turn);
    (app, scratch)
}

fn fence(json: &str) -> String {
    format!("Mirá:\n\n```hangar\n{json}\n```\n\nListo.")
}

fn shows(app: &App, said: &str) -> bool {
    ui(app).find(said).is_ok()
}

#[test]
fn options_draw_as_cards_with_the_recommended_one_marked_not_as_code() {
    let (app, _scratch) = answer(&fence(
        r#"{"type":"options","title":"¿Qué base usamos?","options":[
            {"name":"Postgres","summary":"Relacional y probada","pros":["SQL completo"],"cons":["Más operación"],"cost":"$$","recommended":true},
            {"name":"SQLite","summary":"Un archivo"}]}"#,
    ));
    for said in ["¿Qué base usamos?", "Postgres", "SQLite", "Recomendada", "SQL completo", "$$"] {
        assert!(shows(&app, said), "{said} is on screen");
    }
    assert!(!shows(&app, "Ajustar"), "no code header: the block is drawn, not listed");
}

#[test]
fn stats_show_their_values_and_deltas() {
    let (app, _scratch) = answer(&fence(
        r#"{"type":"stats","items":[{"label":"Usuarios","value":1200,"delta":"+12%","tone":"ok"},{"label":"Errores","value":"3"}]}"#,
    ));
    for said in ["Usuarios", "1200", "+12%", "Errores", "3"] {
        assert!(shows(&app, said), "{said} is on screen");
    }
}

#[test]
fn a_flow_shows_its_node_labels() {
    let (app, _scratch) = answer(&fence(
        r#"{"type":"flow","nodes":[{"id":"a","label":"Pedido"},{"id":"b","label":"Pago","tone":"ok"},{"id":"c","label":"Envío"}],
            "edges":[{"from":"a","to":"b","label":"paga"},{"from":"b","to":"c"},{"from":"c","to":"a"}]}"#,
    ));
    for said in ["Pedido", "Pago", "Envío"] {
        assert!(shows(&app, said), "{said} is on screen");
    }
}

#[test]
fn charts_show_their_legend_and_a_pie_its_shares() {
    let (app, _scratch) = answer(&fence(
        r#"{"type":"chart","kind":"bar","labels":["ene","feb"],"series":[{"name":"Ventas","values":[3,5]},{"name":"Costos","values":[2,4]}],"unit":"USD"}"#,
    ));
    assert!(shows(&app, "Ventas") && shows(&app, "Costos"), "the legend names the series");
    let (app, _scratch) = answer(&fence(
        r#"{"type":"chart","kind":"donut","labels":["Rust","Go"],"series":[{"values":[3,1]}]}"#,
    ));
    assert!(shows(&app, "Rust") && shows(&app, "75 %") && shows(&app, "25 %"));
}

#[test]
fn the_list_components_show_their_words() {
    let blocks = [
        r#"{"type":"steps","steps":[{"label":"Leer el código","status":"done"},{"label":"Escribir tests","status":"doing"}]}"#,
        r#"{"type":"timeline","events":[{"at":"10:00","label":"Deploy a staging"}]}"#,
        r#"{"type":"callout","tone":"warn","text":"La migración bloquea la tabla"}"#,
        r#"{"type":"kv","rows":[["Rama","main"]]}"#,
        r#"{"type":"progress","items":[{"label":"Cobertura","value":30,"max":40}]}"#,
        r#"{"type":"tree","paths":["src/app.rs","src/chat/mod.rs"],"highlight":["src/app.rs"]}"#,
        r#"{"type":"diff","path":"a.rs","before":"let x = 1;","after":"let x = 2;"}"#,
    ];
    let text: String = blocks.iter().map(|b| format!("```hangar\n{b}\n```\n\n")).collect();
    let (app, _scratch) = answer(&text);
    for said in [
        "1 de 2 hechos",
        "Escribir tests",
        "Deploy a staging",
        "La migración bloquea la tabla",
        "Rama",
        "main",
        "Cobertura",
        "30 / 40 · 75 %",
        "chat",
        "app.rs",
        "let x = 2;",
        "+1",
    ] {
        assert!(shows(&app, said), "{said} is on screen");
    }
}

#[test]
fn a_json_tree_opens_a_folded_branch_on_a_click() {
    let (mut app, _scratch) =
        answer(&fence(r#"{"type":"json","data":{"pedido":{"cliente":{"nombre":"Ana"}}}}"#));
    assert!(shows(&app, "pedido:") && shows(&app, "cliente:"), "the first levels are open");
    assert!(!shows(&app, "nombre:"), "deeper ones start folded");
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("cliente:").expect("the folded branch is a button");
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert!(shows(&app, "nombre:") && shows(&app, "\"Ana\""), "open, it shows what it holds");
}

#[test]
fn a_missing_picture_says_so_in_spanish() {
    let scratch = Scratch::new();
    let missing = scratch.0.join("no-esta.png");
    let written = missing.to_string_lossy().replace('\\', "/");
    let json = format!(r#"{{"type":"image","path":"{written}","caption":"Antes del cambio"}}"#);
    let (mut app, _chat) = answer(&fence(&json));
    assert!(shows(&app, "Antes del cambio"));
    // The window reads it on a worker thread once it comes into view; here, by hand.
    let path = crate::chat::media::resolve(&written, std::path::Path::new(""));
    let read = crate::chat::components::read_picture(path);
    run(&mut app, vec![Message::Chat(ChatMsg::Visual(read))]);
    assert!(shows(&app, "No encontré la imagen"), "a short note instead of the picture");
}

#[test]
fn a_fence_that_cannot_be_read_stays_code() {
    for broken in
        [r#"{"type":"carrusel","items":[1]}"#, r#"{"type":"stats", "#, r#"{"type":"options"}"#]
    {
        let (app, _scratch) = answer(&fence(broken));
        assert!(shows(&app, "Ajustar"), "{broken}: it has a code block's header");
        assert!(shows(&app, "Copiar"), "{broken}: and it can be copied");
    }
}

#[test]
fn ordinary_code_blocks_draw_as_before() {
    for (language, body) in [("json", r#"{"a": 1}"#), ("rust", "fn main() {}")] {
        let (app, _scratch) = answer(&format!("Así:\n\n```{language}\n{body}\n```"));
        assert!(shows(&app, language), "the header names {language}");
        assert!(shows(&app, "Copiar") && shows(&app, "Ajustar"));
    }
}
