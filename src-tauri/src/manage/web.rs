//! Gemini の Web 検索。検索は Gemini API がサーバー側で実行し、必要かどうかは AI が質問ごとに判断する。
//! ここではリクエストに付けるツールの定義と、回答に付いてくる参照元の取り出し・表示を扱う。

use serde_json::{json, Value};

/// 回答の参照元
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub title: String,
    pub url: String,
}

/// googleSearch: Web 検索 / urlContext: 質問に書かれた URL や検索結果のページの本文を読む
pub fn tools() -> Value {
    json!([{ "googleSearch": {} }, { "urlContext": {} }])
}

/// 回答の根拠になったページ。根拠が示されていない場合だけ、読んだページを参照元とする
/// (urlMetadata は根拠にならなかったページも含み、タイトルがない)。
pub fn sources(v: &Value) -> Vec<Source> {
    let candidate = &v["candidates"][0];
    let mut sources = Vec::new();
    for chunk in items(&candidate["groundingMetadata"]["groundingChunks"]) {
        push(&mut sources, &chunk["web"]["uri"], &chunk["web"]["title"]);
    }
    if !sources.is_empty() {
        return sources;
    }
    for page in items(&candidate["urlContextMetadata"]["urlMetadata"]) {
        if page["urlRetrievalStatus"] == "URL_RETRIEVAL_STATUS_SUCCESS" {
            push(&mut sources, &page["retrievedUrl"], &Value::Null);
        }
    }
    sources
}

/// Google の検索候補 (HTML)。検索結果に基づく回答と一緒に、そのまま表示することが求められている。
pub fn search_suggestions(v: &Value) -> Option<&str> {
    v["candidates"][0]["groundingMetadata"]["searchEntryPoint"]["renderedContent"].as_str()
}

/// 回答の下に表示する参照元の HTML。参照元がなければ空文字。
/// search_suggestions は独自の CSS を含むため、フロントエンドが Shadow DOM に展開する
/// (src/common/references.ts)。
pub fn references_html(sources: &[Source], search_suggestions: Option<&str>) -> String {
    let mut html = String::new();
    if !sources.is_empty() {
        html.push_str("<div class=\"web-sources\"><p>参照元</p><ol>");
        for source in sources {
            html.push_str(&format!(
                "<li><a href=\"{}\">{}</a></li>",
                escape_html(&source.url),
                escape_html(&source.title)
            ));
        }
        html.push_str("</ol></div>");
    }
    if let Some(suggestions) = search_suggestions {
        html.push_str(&format!(
            "<div class=\"search-suggestions\" data-html=\"{}\"></div>",
            escape_html(suggestions)
        ));
    }
    html
}

fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// 同じ URL は 1 回だけ載せる。タイトルがなければ URL を表示する。
fn push(sources: &mut Vec<Source>, url: &Value, title: &Value) {
    let Some(url) = url.as_str() else { return };
    let is_web = url.starts_with("https://") || url.starts_with("http://");
    if !is_web || sources.iter().any(|s| s.url == url) {
        return;
    }
    let title = title.as_str().map(str::trim).filter(|t| !t.is_empty());
    sources.push(Source {
        title: title.unwrap_or(url).to_string(),
        url: url.to_string(),
    });
}

/// `$` は、フロントエンドの renderMath が数式の区切りと解釈しないよう文字参照にする
fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('$', "&#36;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(title: &str, url: &str) -> Source {
        Source {
            title: title.to_string(),
            url: url.to_string(),
        }
    }

    #[test]
    fn sources_are_the_pages_that_ground_the_answer() {
        let mut v = json!({ "candidates": [{
            "groundingMetadata": {
                "searchEntryPoint": { "renderedContent": "<style></style><div>候補</div>" },
                "groundingChunks": [
                    { "web": { "uri": "https://example.com/a", "title": "Page A" } },
                    { "web": { "uri": "https://example.com/a", "title": "Page A" } },
                    { "web": { "uri": "javascript:alert(1)", "title": "bad" } },
                    { "maps": { "uri": "https://maps.example.com" } },
                ],
            },
            "urlContextMetadata": { "urlMetadata": [
                { "retrievedUrl": "https://example.com/b", "urlRetrievalStatus": "URL_RETRIEVAL_STATUS_SUCCESS" },
                { "retrievedUrl": "https://example.com/c", "urlRetrievalStatus": "URL_RETRIEVAL_STATUS_ERROR" },
            ]},
        }]});
        assert_eq!(sources(&v), vec![source("Page A", "https://example.com/a")]);
        assert_eq!(
            search_suggestions(&v),
            Some("<style></style><div>候補</div>")
        );

        // 根拠が示されていなければ、読み取りに成功したページを使う
        v["candidates"][0]["groundingMetadata"] = Value::Null;
        assert_eq!(
            sources(&v),
            vec![source("https://example.com/b", "https://example.com/b")]
        );
    }

    #[test]
    fn answers_without_search_have_no_references() {
        let v = json!({ "candidates": [{ "content": { "parts": [{ "text": "hi" }] } }] });
        assert!(sources(&v).is_empty());
        assert_eq!(search_suggestions(&v), None);
        assert_eq!(references_html(&[], None), "");
    }

    #[test]
    fn references_are_escaped() {
        let html = references_html(
            &[source("<b>$1 & $2</b>", "https://example.com/?a=1&b=\"2\"")],
            Some("<a class=\"chip\">x</a>"),
        );
        assert!(html.contains(
            "<a href=\"https://example.com/?a=1&amp;b=&quot;2&quot;\">&lt;b&gt;&#36;1 &amp; &#36;2&lt;/b&gt;</a>"
        ));
        assert!(html.contains("data-html=\"&lt;a class=&quot;chip&quot;&gt;x&lt;/a&gt;\""));
        assert!(!html.contains('$'));
    }
}
