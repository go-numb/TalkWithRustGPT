use crate::manage::{self, message::Message, utils, web};

use super::utils::get_env;
use reqwest::Client;
use serde_json::{json, Value};
use std::{
    result::Result,
    sync::{Arc, Mutex},
};
use tauri::State;

#[tauri::command]
pub async fn gemini_request(
    b: u8,
    msg: &str,
    src: &str,
    web_search: bool,
    state: State<'_, Arc<Mutex<manage::message::Shelf>>>,
) -> Result<String, String> {
    let start_time = chrono::Local::now();

    let (high, low) = model();
    let (set_model, _max_tokens) = if b == 1 {
        (high.as_str(), 8192)
    } else {
        (low.as_str(), 8192)
    };

    // add new request message, and get message history
    let (messages, system_prompt) = {
        let set_src = if src.is_empty() {
            None
        } else {
            Some(src.to_string())
        };
        let mut mut_shelf = state.lock().unwrap();
        mut_shelf.add_to_messages("user".to_string(), msg.to_string(), set_src);

        let guard_shelf = mut_shelf.clone();

        let system_prompts = mut_shelf.system_messages.get();
        let system_prompt = if !system_prompts.is_empty() {
            // 最期の配列をStringで出力
            let prompt = system_prompts.last().unwrap();
            prompt.content.to_string()
        } else {
            "".to_string()
        };

        (guard_shelf.get_messages(), system_prompt)
    };

    // request
    let body = request_body(&messages, &system_prompt, web_search);
    let res = match inner(set_model, body).await {
        Ok(res) => res,
        Err(e) => return Err(format!("Request error: {}", e)),
    };

    // get response message and token count
    let (text, token_count) =
        manage::utils::get_content_for_gemini(&res).map_err(|e| format!("Error: {}", e))?;

    // メッセージを履歴に追加
    {
        let mut mut_shelf = state.lock().unwrap();
        mut_shelf.add_to_messages("assistant".to_string(), text.clone(), None);
    }

    manage::utils::say(text.to_string());

    // 参照元は表示だけに使い、会話履歴と棒読みちゃんには回答の本文だけを渡す
    let html = manage::utils::convert_markdown_to_html(text.as_str())?
        + &web::references_html(&web::sources(&res), web::search_suggestions(&res));

    Ok(manage::utils::create_response(
        html.as_str(),
        set_model,
        token_count,
        start_time,
    ))
}

pub fn model() -> (String, String) {
    let (mut high_model, mut low_model) = utils::model_high_and_low("GEMINI_MODELS");
    high_model = if high_model.is_empty() {
        String::from("gemini-2.0-flash")
    } else {
        high_model
    };
    low_model = if low_model.is_empty() {
        String::from("gemini-2.0-flash")
    } else {
        low_model
    };

    (high_model, low_model)
}

fn request_body(messages: &[Message], system_prompt: &str, web_search: bool) -> Value {
    let mut body = json!({
        "contents": messages.iter().map(|m| {
            json!({
                // roleがuserの場合はuser、それ以外はmodel as assistant
                "role": if m.role == "user" { "user" } else { "model" },
                "parts": to_content(m.clone()),
            })
        }).collect::<Vec<_>>(),
    });
    if !system_prompt.is_empty() {
        body["systemInstruction"] = json!({ "parts": [{ "text": system_prompt }] });
    }
    if web_search {
        body["tools"] = web::tools();
    }
    body
}

pub fn to_content(message: Message) -> Value {
    if message.src.is_none() {
        json!([{ "text": message.content }])
    } else {
        let src = message.src.unwrap();
        let media_type = if src.contains("data:image/png") {
            "image/png"
        } else {
            "image/jpeg"
        };
        // remove "data:image/png;base64,"
        let src = src.replace("data:image/png;base64,", "");
        let src = src.replace("data:image/jpeg;base64,", "");

        json!([{
            "text": message.content,
        },
        {
            "inline_data": {
                "mime_type":media_type,
                "data": src,
            }
        }])
    }
}
pub async fn inner(model: &str, body: Value) -> Result<Value, String> {
    let keys = get_env().await.unwrap();
    // println!("keys: {:?}", keys);

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
        model, keys.google_key
    );

    // リクエストを送信
    let client = Client::new();
    let res = match client
        .post(url)
        .header("content-type", "application/json")
        .json(&body)
        .send()
        .await
    {
        Ok(response) => response,
        Err(err) => {
            return Err(format!("Request error: {}", err));
        }
    };

    match res.json().await {
        Ok(json) => Ok(json),
        Err(err) => Err(format!("JSON parse error: {}", err)),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::manage::utils::get_content_for_gemini;

    use super::*;
    use base64::Engine;
    use serde_json::json;

    fn message(role: &str, content: &str) -> Message {
        Message {
            role: role.to_string(),
            content: content.to_string(),
            src: None,
        }
    }

    #[test]
    fn test_request_body_adds_tools_only_when_web_search_is_on() {
        let messages = [message("user", "質問"), message("assistant", "回答")];

        let off = request_body(&messages, "", false);
        assert_eq!(
            off,
            json!({ "contents": [
                { "role": "user", "parts": [{ "text": "質問" }] },
                { "role": "model", "parts": [{ "text": "回答" }] },
            ]})
        );

        let on = request_body(&messages, "厳格に", true);
        assert_eq!(on["contents"], off["contents"]);
        assert_eq!(on["systemInstruction"]["parts"][0]["text"], "厳格に");
        assert_eq!(
            on["tools"],
            json!([{ "googleSearch": {} }, { "urlContext": {} }])
        );
    }

    /// 実 API を呼ぶ。GOOGLE_GEMINI_API_KEY を設定して `cargo test -- --ignored live` で実行する。
    /// モデルは GEMINI_MODELS の 2 つを使う。
    #[tokio::test]
    #[ignore]
    async fn live_gemini_web_search_returns_sources() {
        dotenv::dotenv().ok();
        let (high, low) = model();
        for use_model in [high, low] {
            // 会話の続きとして、検索が必要な質問と URL を読む質問をする
            let mut messages = vec![message("user", "こんにちは"), message("assistant", "こんにちは。")];
            for question in [
                "今日の東京の天気をWebで検索して、1文で教えてください。",
                "https://www.rust-lang.org/ を読んで、1文で要約してください。",
            ] {
                messages.push(message("user", question));
                let res = inner(&use_model, request_body(&messages, "簡潔に答える", true))
                    .await
                    .unwrap();
                let (text, tokens) = get_content_for_gemini(&res)
                    .unwrap_or_else(|e| panic!("{}: {}", use_model, e));
                let sources = web::sources(&res);
                println!("{} ({} tokens): {}\n{:?}", use_model, tokens, text, sources);
                assert!(!sources.is_empty(), "{}: {}", use_model, question);
                messages.push(message("assistant", &text));
            }
        }
    }

    #[tokio::test]
    async fn test_request() {
        dotenv::dotenv().ok();

        let use_model = "gemini-1.5-flash";

        let filepath = Path::new(r"D:\Download\evangelion_tv4_title.png");
        let data_type =
            utils::get_file_type_by_extension(filepath.file_name().unwrap().to_str().unwrap())
                .unwrap();
        let file_data = match std::fs::read(filepath) {
            Ok(data) => data,
            Err(e) => panic!("Failed to read file: {}", e),
        };

        let data = base64::engine::general_purpose::STANDARD.encode(file_data);
        // 最初の20文字だけ表示
        println!("data: {}, {:?}", data_type, &data[..20]);

        let body = json!({
            "contents": [{

                "parts": [
                    {
                        "text": "今日の東京の天気を教えて下さい。台風などの特殊状況もあれば合わせて教えて下さい。",
                    },
                    {
                        "inline_data": {
                            "mime_type":data_type,
                            "data": data,
                        }
                    }
                ],

            }]
        });

        let res = inner(use_model, body).await;
        match res {
            Ok(value) => {
                let (text, tokens) = match get_content_for_gemini(&value) {
                    Ok(v) => v,
                    Err(e) => (format!("Failed to get content: {}", e), 0),
                };
                println!("tokens: {}", tokens);
                println!("response: {:?}", text);
                // to temp file
                let path = Path::new(r"D:\Download\response.txt");
                match std::fs::write(path, value.to_string()) {
                    Ok(_) => println!("Wrote to file: {:?}", path),
                    Err(e) => panic!("Failed to write file: {}", e),
                }
            }
            Err(e) => panic!("Failed to request: {}", e),
        };
    }
}
