use serde_json::{Map, Value, json};

fn walk<'a>(value: &'a Value, visit: &mut dyn FnMut(&str, &'a Value) -> bool) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if !visit(key, child) {
                    walk(child, visit);
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|child| walk(child, visit)),
        _ => {}
    }
}

fn find<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(key).or_else(|| map.values().find_map(|v| find(v, key))),
        Value::Array(list) => list.iter().find_map(|v| find(v, key)),
        _ => None,
    }
}

fn label(value: &Value) -> String {
    if let Some(s) = value.as_str() {
        return s.into();
    }
    if let Some(s) = value["simpleText"].as_str().or_else(|| value["content"].as_str()) {
        return s.into();
    }
    value["runs"]
        .as_array()
        .map(|runs| runs.iter().filter_map(|r| r["text"].as_str()).collect())
        .unwrap_or_default()
}

fn first_label(item: &Value, keys: &[&str]) -> String {
    keys.iter().map(|k| label(&item[*k])).find(|s| !s.is_empty()).unwrap_or_default()
}

fn image(list: &Value) -> String {
    let url = list
        .as_array()
        .and_then(|l| l.last())
        .and_then(|i| i["url"].as_str())
        .unwrap_or_default();
    match url.strip_prefix("//") {
        Some(rest) => format!("https://{rest}"),
        None => url.into(),
    }
}

fn thumbnail(id: &str) -> String {
    format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")
}

fn channel_id(value: &Value) -> String {
    let mut found = String::new();
    walk(value, &mut |key, child| {
        if found.is_empty() && key == "browseId" {
            if let Some(id) = child.as_str().filter(|s| s.starts_with("UC")) {
                found = id.into();
            }
        }
        false
    });
    found
}

fn renderer(item: &Value) -> Option<Value> {
    let id = item["videoId"].as_str()?;
    let title = first_label(item, &["title", "headline"]);
    if title.is_empty() {
        return None;
    }
    let owner_keys = ["ownerText", "longBylineText", "shortBylineText"];
    let owner = owner_keys.iter().map(|k| &item[*k]).find(|v| !label(v).is_empty());
    let mut duration = label(&item["lengthText"]);
    if duration.is_empty() {
        if let Some(status) = find(&item["thumbnailOverlays"], "thumbnailOverlayTimeStatusRenderer") {
            duration = label(&status["text"]);
        }
    }
    let mut views = first_label(item, &["shortViewCountText", "viewCountText"]);
    let mut published = label(&item["publishedTimeText"]);
    if views.is_empty() && published.is_empty() {
        let info = label(&item["videoInfo"]);
        let mut parts = info.split('•').map(str::trim);
        views = parts.next().unwrap_or_default().into();
        published = parts.next().unwrap_or_default().into();
    }
    Some(json!({
        "id": id,
        "title": title,
        "channel": owner.map(label).unwrap_or_default(),
        "channelId": owner.map(channel_id).unwrap_or_default(),
        "avatar": find(&item["channelThumbnailSupportedRenderers"], "thumbnails").map(image).unwrap_or_default(),
        "views": views,
        "published": published,
        "duration": duration,
        "thumbnail": thumbnail(id),
    }))
}

fn lockup(item: &Value) -> Option<Value> {
    if item["contentType"].as_str() != Some("LOCKUP_CONTENT_TYPE_VIDEO") {
        return None;
    }
    let id = item["contentId"].as_str()?;
    let meta = &item["metadata"]["lockupMetadataViewModel"];
    let title = label(&meta["title"]);
    if title.is_empty() {
        return None;
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    if let Some(list) = meta["metadata"]["contentMetadataViewModel"]["metadataRows"].as_array() {
        for row in list {
            let parts: Vec<String> = row["metadataParts"]
                .as_array()
                .map(|p| p.iter().map(|x| label(&x["text"])).filter(|s| !s.is_empty()).collect())
                .unwrap_or_default();
            if !parts.is_empty() {
                rows.push(parts);
            }
        }
    }
    let mut parts: Vec<String> = rows.into_iter().flatten().collect();
    let has_channel = parts.first().is_some_and(|p| !is_count(p));
    let channel = if has_channel { parts.remove(0) } else { String::new() };
    let mut duration = String::new();
    walk(&item["contentImage"], &mut |key, child| {
        if duration.is_empty() && key == "thumbnailBadgeViewModel" {
            duration = label(&child["text"]);
        }
        false
    });
    Some(json!({
        "id": id,
        "title": title,
        "channel": channel,
        "channelId": channel_id(meta),
        "avatar": find(&meta["image"], "sources").map(image).unwrap_or_default(),
        "views": parts.first().cloned().unwrap_or_default(),
        "published": parts.get(1).cloned().unwrap_or_default(),
        "duration": duration,
        "thumbnail": thumbnail(id),
    }))
}

fn is_count(part: &str) -> bool {
    let lower = part.to_lowercase();
    lower.contains("view") || lower.contains("watching") || lower.ends_with(" ago")
}

pub fn feed(root: &Value) -> Value {
    let mut videos = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut next = Value::Null;
    walk(root, &mut |key, child| {
        let video = match key {
            "videoRenderer" | "compactVideoRenderer" | "gridVideoRenderer" | "playlistVideoRenderer" => renderer(child),
            "lockupViewModel" => lockup(child),
            "continuationItemRenderer" | "continuationItemViewModel" => {
                if let Some(token) = find(child, "token") {
                    next = token.clone();
                }
                return true;
            }
            "frameworkUpdates" | "header" | "topbar" => return true,
            _ => return false,
        };
        if let Some(video) = video {
            if seen.insert(video["id"].as_str().unwrap_or_default().to_string()) {
                videos.push(video);
            }
        }
        true
    });
    json!({ "videos": videos, "next": next })
}

pub fn channel(root: &Value) -> Value {
    let mut out = feed(root);
    let meta = &root["metadata"]["channelMetadataRenderer"];
    if meta.is_object() {
        out["title"] = json!(label(&meta["title"]));
        out["avatar"] = json!(image(&meta["avatar"]["thumbnails"]));
        out["description"] = json!(label(&meta["description"]));
    }
    out
}

pub fn watch(root: &Value) -> Value {
    let columns = &root["contents"]["twoColumnWatchNextResults"];
    let main = &columns["results"];
    let empty = Value::Null;
    let primary = find(main, "videoPrimaryInfoRenderer").unwrap_or(&empty);
    let secondary = find(main, "videoSecondaryInfoRenderer").unwrap_or(&empty);
    let owner = find(secondary, "videoOwnerRenderer").unwrap_or(&empty);

    let mut likes = String::new();
    if let Some(button) = find(primary, "likeButtonViewModel") {
        if let Some(view) = find(button, "buttonViewModel") {
            likes = label(&view["title"]);
        }
    }
    let rating = find(primary, "likeStatus")
        .or_else(|| find(&root["frameworkUpdates"], "likeStatus"))
        .and_then(Value::as_str)
        .unwrap_or("INDIFFERENT");
    let subscribed = find(&root["frameworkUpdates"], "subscriptionStateEntity")
        .and_then(|e| e["subscribed"].as_bool())
        .or_else(|| find(secondary, "subscribed").and_then(Value::as_bool))
        .unwrap_or(false);

    let mut comments = Value::Null;
    walk(main, &mut |key, child| {
        if key == "itemSectionRenderer" && child["sectionIdentifier"].as_str() == Some("comment-item-section") {
            if let Some(token) = find(child, "token") {
                comments = token.clone();
            }
            return true;
        }
        false
    });

    let related = feed(&columns["secondaryResults"]);
    let count = find(primary, "videoViewCountRenderer").unwrap_or(&empty);
    json!({
        "title": label(&primary["title"]),
        "views": first_label(count, &["viewCount", "shortViewCount"]),
        "date": first_label(primary, &["relativeDateText", "dateText"]),
        "channel": label(&owner["title"]),
        "channelId": channel_id(owner),
        "avatar": image(&owner["thumbnail"]["thumbnails"]),
        "subscribers": label(&owner["subscriberCountText"]),
        "description": label(&secondary["attributedDescription"]),
        "likes": likes,
        "rating": rating,
        "subscribed": subscribed,
        "comments": comments,
        "related": related["videos"],
        "relatedNext": related["next"],
    })
}

pub fn comments(root: &Value) -> Value {
    let mut items = Vec::new();
    walk(&root["frameworkUpdates"], &mut |key, child| {
        if key != "commentEntityPayload" {
            return false;
        }
        items.push(json!({
            "author": label(&child["author"]["displayName"]),
            "avatar": child["author"]["avatarThumbnailUrl"].as_str().unwrap_or_default(),
            "text": label(&child["properties"]["content"]),
            "published": label(&child["properties"]["publishedTime"]),
            "likes": label(&child["toolbar"]["likeCountNotliked"]),
            "reply": child["properties"]["replyLevel"].as_u64().unwrap_or(0) > 0,
        }));
        true
    });
    let mut next = Value::Null;
    walk(&root["onResponseReceivedEndpoints"], &mut |key, child| {
        if key == "continuationItems" {
            if let Some(last) = child.as_array().and_then(|l| l.last()) {
                if let Some(token) = find(&last["continuationItemRenderer"], "token") {
                    next = token.clone();
                }
            }
            return true;
        }
        false
    });
    json!({ "comments": items, "next": next })
}

pub fn account(root: &Value) -> Value {
    let header = find(root, "activeAccountHeaderRenderer");
    let mut out = Map::new();
    out.insert("signedIn".into(), json!(header.is_some()));
    if let Some(header) = header {
        out.insert("name".into(), json!(label(&header["accountName"])));
        out.insert("avatar".into(), json!(image(&header["accountPhoto"]["thumbnails"])));
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_video_renderers_and_continuation() {
        let root = json!({ "contents": [
            { "richItemRenderer": { "content": { "videoRenderer": {
                "videoId": "abc", "title": { "runs": [{ "text": "Hello " }, { "text": "world" }] },
                "ownerText": { "runs": [{ "text": "Maker", "navigationEndpoint": { "browseEndpoint": { "browseId": "UC1" } } }] },
                "lengthText": { "simpleText": "4:05" }, "shortViewCountText": { "simpleText": "1K views" }
            }}}},
            { "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "NEXT" } } } }
        ]});
        let out = feed(&root);
        assert_eq!(out["videos"][0]["title"], "Hello world");
        assert_eq!(out["videos"][0]["channelId"], "UC1");
        assert_eq!(out["videos"][0]["duration"], "4:05");
        assert_eq!(out["next"], "NEXT");
    }

    #[test]
    fn reads_lockups() {
        let root = json!({ "lockupViewModel": {
            "contentType": "LOCKUP_CONTENT_TYPE_VIDEO", "contentId": "xyz",
            "contentImage": { "thumbnailViewModel": { "overlays": [{ "thumbnailBottomOverlayViewModel": { "badges": [{ "thumbnailBadgeViewModel": { "text": "12:00" } }] } }] } },
            "metadata": { "lockupMetadataViewModel": { "title": { "content": "Title" }, "metadata": { "contentMetadataViewModel": { "metadataRows": [
                { "metadataParts": [{ "text": { "content": "Channel" } }] },
                { "metadataParts": [{ "text": { "content": "5 views" } }, { "text": { "content": "1 day ago" } }] }
            ]}}}}
        }});
        let video = &feed(&root)["videos"][0];
        assert_eq!(video["channel"], "Channel");
        assert_eq!(video["views"], "5 views");
        assert_eq!(video["published"], "1 day ago");
        assert_eq!(video["duration"], "12:00");
    }

    #[test]
    fn reads_watch_page() {
        let root = json!({ "contents": { "twoColumnWatchNextResults": {
            "results": { "results": { "contents": [
                { "videoPrimaryInfoRenderer": { "title": { "runs": [{ "text": "T" }] }, "videoActions": { "likeButtonViewModel": {
                    "likeStatusEntity": { "likeStatus": "LIKE" }, "toggle": { "buttonViewModel": { "title": "9K" } } } } } },
                { "videoSecondaryInfoRenderer": { "owner": { "videoOwnerRenderer": { "title": { "runs": [{ "text": "C" }] } } }, "attributedDescription": { "content": "D" } } },
                { "itemSectionRenderer": { "sectionIdentifier": "comment-item-section", "contents": [{ "continuationItemRenderer": { "token": "CM" } }] } }
            ]}},
            "secondaryResults": { "secondaryResults": { "results": [] } }
        }}});
        let out = watch(&root);
        assert_eq!(out["title"], "T");
        assert_eq!(out["likes"], "9K");
        assert_eq!(out["rating"], "LIKE");
        assert_eq!(out["description"], "D");
        assert_eq!(out["comments"], "CM");
    }

    #[test]
    fn reads_comments() {
        let root = json!({ "frameworkUpdates": { "entityBatchUpdate": { "mutations": [{ "payload": { "commentEntityPayload": {
            "author": { "displayName": "@a" }, "properties": { "content": { "content": "hi" }, "publishedTime": "now" }, "toolbar": { "likeCountNotliked": "2" }
        }}}]}}});
        assert_eq!(comments(&root)["comments"][0]["text"], "hi");
    }
}
