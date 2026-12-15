//! Page Business Central dari panel extension: docs resmi yang `ms.search.form`-nya
//! memuat page itu disebut ke model dan didahulukan saat sumber rujukannya dicari.

use super::*;
use axum::routing::post;

const NOTE: &str = "[Konteks dari panel Bakase";

/// Model tiruan: pertanyaan "cari docs" dijawab dengan satu `search_documents` ke sumber rujukan,
/// lalu "Siap." setelah hasilnya ada. Pertanyaan lain langsung dijawab.
fn model_reply(body: &Value) -> String {
    let input = body["input"].as_array().unwrap();
    let searched = input
        .iter()
        .any(|item| item["type"] == "function_call_output");
    let wants_search = input
        .iter()
        .any(|item| item["role"] == "user" && item["content"].to_string().contains("cari docs"));
    let (event, output) = if wants_search && !searched {
        let arguments = json!({ "query": "orders", "source": "Umum", "limit": 1 });
        let item = json!({
            "type": "function_call",
            "name": "search_documents",
            "call_id": "cari",
            "arguments": arguments.to_string(),
        });
        (
            json!({ "type": "response.output_item.added", "item": item }),
            json!([item]),
        )
    } else {
        (
            json!({ "type": "response.output_text.delta", "delta": "Siap." }),
            json!([]),
        )
    };
    let done = json!({ "type": "response.completed", "response": { "output": output } });
    format!("data: {event}\n\ndata: {done}\n\ndata: [DONE]\n\n")
}

#[tokio::test]
async fn bc_page_names_its_docs_and_puts_them_first_in_reference_search() {
    let learn = "https://learn.microsoft.com/en-us/dynamics365/business-central";
    let sidecar = format!(
        "# path\turl\tms.search.form\nSales orders.md\t{learn}/sales-orders\t42, 9305\nOrders overview.md\t{learn}/orders\t21\n"
    );
    // Halaman yang cocok dengan page 42 hanya sekali menyebut "orders", jadi tanpa page BC
    // peringkatnya di bawah ringkasan yang menyebutnya berkali-kali.
    let (docs, base) = docs_state_files(
        0,
        &[
            (
                "umum/Sales orders.md",
                b"# Sales orders\n\nFill in the customer and the lines, then post.".to_vec(),
            ),
            (
                "umum/Orders overview.md",
                b"# Orders overview\n\nOrders, orders, and more orders: service orders and transfer orders."
                    .to_vec(),
            ),
            ("umum/.learn.tsv", sidecar.into_bytes()),
        ],
    )
    .await;
    let mut sources = docs.sources.as_ref().clone();
    sources[1].rujukan = true;

    let seen = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let log = seen.clone();
    let mock = Router::new().route(
        "/openai/v1/responses",
        post(move |Json(body): Json<Value>| {
            log.lock().unwrap().push(body.clone());
            let reply = model_reply(&body);
            async move { ([(header::CONTENT_TYPE, "text/event-stream")], reply) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, mock).await });
    let mut state = state_with(docs.db.clone(), docs.docs.clone(), sources);
    Arc::get_mut(&mut state).unwrap().llm = Llm::new(&config::AzureConfig {
        endpoint: format!("http://{address}"),
        deployment: "sintetis".into(),
        api_version: String::new(),
        api_key: "sintetis".into(),
        context_tokens: 128_000,
    });
    let app = router(state);
    let admin = admin_cookie(&app).await;
    let requests =
        |seen: &Arc<std::sync::Mutex<Vec<Value>>>| std::mem::take(&mut *seen.lock().unwrap());
    let note_in = |request: &Value| -> Option<String> {
        let input = request["input"].as_array().unwrap();
        let at = input
            .iter()
            .position(|item| item["content"].to_string().contains(NOTE))?;
        // Tepat sebelum pertanyaan terakhir.
        assert_eq!(at + 1, input.len() - 1, "{input:?}");
        Some(input[at]["content"].as_str().unwrap().to_owned())
    };

    // Page 42: catatan menyebut docs-nya, dan pencarian sumber rujukan mendahulukannya.
    let (status, sse) = chat(
        &app,
        &admin,
        json!({ "message": "Tolong cari docs page ini", "bc_page": 42 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(sse.contains("Siap."), "{sse}");
    let sent = requests(&seen);
    assert_eq!(sent.len(), 2, "pertanyaan lalu hasil search_documents");
    let note = note_in(&sent[0]).expect("catatan page BC");
    assert!(note.contains("nomor 42"), "{note}");
    assert!(note.contains(r#""Sales orders" (sumber Umum)"#), "{note}");
    assert!(!note.contains("Orders overview"), "{note}");
    let output = sent[1]["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "function_call_output")
        .unwrap()["output"]
        .to_string();
    assert!(output.contains("Fill in the customer"), "{output}");
    assert!(!output.contains("transfer orders"), "{output}");

    // Tanpa page BC, pencarian yang sama memakai peringkat biasa dan tidak ada catatan.
    let (status, _) = chat(&app, &admin, json!({ "message": "Tolong cari docs" })).await;
    assert_eq!(status, StatusCode::OK);
    let sent = requests(&seen);
    assert_eq!(note_in(&sent[0]), None);
    let output = sent[1]["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "function_call_output")
        .unwrap()["output"]
        .to_string();
    assert!(output.contains("transfer orders"), "{output}");

    // Nomor yang tidak wajar atau tanpa docs diabaikan; chat tetap jalan.
    for page in [
        json!(7),
        json!(0),
        json!(-5),
        json!("42"),
        json!(1e12),
        json!(null),
    ] {
        let (status, sse) = chat(&app, &admin, json!({ "message": "Halo", "bc_page": page })).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert!(sse.contains("Siap."), "{page}: {sse}");
        let sent = requests(&seen);
        assert_eq!(note_in(&sent[0]), None, "{page}");
    }
    server.abort();
    drop((app, docs));
    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test]
async fn bc_page_is_ignored_without_readable_reference_sources() {
    let sidecar =
        "# path\turl\tms.search.form\nSales orders.md\thttps://learn.microsoft.com/en-us/x\t42\n";
    let (docs, base) = docs_state_files(
        0,
        &[
            ("review/Sales orders.md", b"# Sales orders\n\nIsi.".to_vec()),
            ("review/.learn.tsv", sidecar.as_bytes().to_vec()),
            ("umum/Lain.md", b"# Lain\n\nIsi.".to_vec()),
            ("umum/.learn.tsv", sidecar.as_bytes().to_vec()),
        ],
    )
    .await;
    // Sumber rujukan khusus Review tidak terbaca user Operasional; sumber biasa tidak pernah dipakai.
    let mut sources = docs.sources.as_ref().clone();
    sources[0].rujukan = true;
    let user = acl::AuthUser {
        id: 999,
        email: "x@example.com".into(),
        name: "X".into(),
        departments: vec!["Operasional".into()],
        big_five: false,
        role: acl::Role::User,
    };
    assert_eq!(reference_page(&sources, &user, 42).await, None);
    let review = acl::AuthUser {
        departments: vec!["Review".into()],
        ..user
    };
    let page = reference_page(&sources, &review, 42).await.unwrap();
    assert!(page.covers("Review") && !page.covers("Umum"));
    drop(docs);
    let _ = std::fs::remove_dir_all(&base);
}
