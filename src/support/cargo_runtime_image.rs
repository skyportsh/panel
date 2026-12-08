//! Which Docker image a server runs (PHP's `App\Support\CargoRuntimeImage`): the selected image
//! when the cargo offers it, else the image with the highest version in its label, else the first.

use serde_json::Value;

/// The cargo's `docker_images` (label → image) in their stored order.
pub fn images(docker_images: Option<&Value>) -> Vec<(String, String)> {
    match docker_images {
        Some(Value::Object(images)) => images
            .iter()
            .filter_map(|(label, image)| image.as_str().map(|image| (label.clone(), image.to_owned())))
            .collect(),
        Some(Value::Array(images)) => images
            .iter()
            .enumerate()
            .filter_map(|(index, image)| image.as_str().map(|image| (index.to_string(), image.to_owned())))
            .collect(),
        _ => Vec::new(),
    }
}

/// The image a server with `selected` runs.
pub fn resolve(docker_images: Option<&Value>, selected: Option<&str>) -> Option<String> {
    let images = images(docker_images);

    if let Some(selected) = selected.filter(|selected| !selected.is_empty())
        && images.iter().any(|(_, image)| image == selected)
    {
        return Some(selected.to_owned());
    }

    let mut highest: Option<(u64, &String)> = None;
    for (label, image) in &images {
        let Some(version) = first_number(label) else {
            continue;
        };
        if highest.is_none_or(|(best, _)| version > best) {
            highest = Some((version, image));
        }
    }
    if let Some((_, image)) = highest {
        return Some(image.clone());
    }

    images.into_iter().next().map(|(_, image)| image)
}

/// The image skyportd is told to run: an admin override as is (it may name an image the cargo
/// does not list), else the user's choice resolved against the cargo, so a choice the cargo no
/// longer offers never reaches the daemon.
pub fn for_daemon(
    override_image: Option<&str>,
    docker_images: Option<&Value>,
    selected: Option<&str>,
) -> Option<String> {
    override_image
        .map(str::trim)
        .filter(|image| !image.is_empty())
        .map(str::to_owned)
        .or_else(|| resolve(docker_images, selected))
}

/// The label of the image [`resolve`] picks.
pub fn label_for(docker_images: Option<&Value>, selected: Option<&str>) -> Option<String> {
    let resolved = resolve(docker_images, selected)?;

    images(docker_images)
        .into_iter()
        .find(|(_, image)| *image == resolved)
        .map(|(label, _)| label)
}

fn first_number(label: &str) -> Option<u64> {
    let digits: String = label
        .chars()
        .skip_while(|character| !character.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();

    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn prefers_the_selected_then_the_highest_version_then_the_first() {
        let images = json!({ "Java 17": "java:17", "Java 21": "java:21", "Other": "other" });
        assert_eq!(resolve(Some(&images), Some("java:17")).as_deref(), Some("java:17"));
        assert_eq!(resolve(Some(&images), Some("missing")).as_deref(), Some("java:21"));
        assert_eq!(resolve(Some(&images), None).as_deref(), Some("java:21"));
        assert_eq!(label_for(Some(&images), None).as_deref(), Some("Java 21"));

        // Insertion order, as in PHP: the first stored image wins when no label has a version.
        let plain = json!({ "Default": "a", "Alt": "b" });
        assert_eq!(resolve(Some(&plain), None).as_deref(), Some("a"));
        assert_eq!(label_for(Some(&plain), Some("b")).as_deref(), Some("Alt"));
        // List indices count as versions, as in PHP, so the last image wins.
        assert_eq!(resolve(Some(&json!(["x", "y"])), None).as_deref(), Some("y"));
        assert_eq!(resolve(None, Some("x")), None);
        assert_eq!(label_for(None, None), None);
        assert_eq!(resolve(Some(&json!({})), None), None);
    }

    #[test]
    fn daemon_gets_the_override_else_a_choice_the_cargo_offers() {
        let images = json!({ "Python 3.11": "py:3.11", "Python 3.12": "py:3.12" });
        assert_eq!(
            for_daemon(Some("py:3.11-debian"), Some(&images), Some("py:3.11")).as_deref(),
            Some("py:3.11-debian")
        );
        assert_eq!(
            for_daemon(Some("  "), Some(&images), Some("py:3.11")).as_deref(),
            Some("py:3.11")
        );
        assert_eq!(
            for_daemon(None, Some(&images), Some("py:3.11")).as_deref(),
            Some("py:3.11")
        );
        assert_eq!(
            for_daemon(None, Some(&images), Some("evil:latest")).as_deref(),
            Some("py:3.11")
        );
        assert_eq!(for_daemon(None, None, Some("evil:latest")), None);
    }
}
