// SPDX-License-Identifier: GPL-2.0-or-later
use crate::HaError;
use url::Url;

/// Normalized Home Assistant endpoints.
///
/// Users normally paste `http://homeassistant.local:8123`, but accepting a
/// WebSocket URL as well keeps the configuration field forgiving.
#[derive(Clone, Debug)]
pub struct HaEndpoint {
    rest_base: Url,
    websocket: Url,
}

impl HaEndpoint {
    pub fn parse(input: &str) -> Result<Self, HaError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(HaError::MissingHost);
        }

        let with_scheme = if input.contains("://") {
            input.to_owned()
        } else {
            format!("http://{input}")
        };

        let mut rest_base = Url::parse(&with_scheme)?;

        match rest_base.scheme() {
            "http" | "https" => {}
            "ws" => {
                rest_base.set_scheme("http").map_err(|_| {
                    HaError::Protocol("could not normalize the WebSocket URL".to_owned())
                })?;
            }
            "wss" => {
                rest_base.set_scheme("https").map_err(|_| {
                    HaError::Protocol("could not normalize the WebSocket URL".to_owned())
                })?;
            }
            other => {
                return Err(HaError::Protocol(format!(
                    "unsupported URL scheme '{other}' (use http, https, ws or wss)"
                )));
            }
        }

        if rest_base.host_str().is_none() {
            return Err(HaError::MissingHost);
        }

        // Treat the configured value as the HA base URL even if the user
        // pasted the WebSocket endpoint.
        let mut path = rest_base.path().trim_end_matches('/').to_owned();
        for suffix in ["/api/websocket", "/api"] {
            if let Some(stripped) = path.strip_suffix(suffix) {
                path = stripped.to_owned();
                break;
            }
        }
        if path.is_empty() {
            path.push('/');
        }
        rest_base.set_path(&path);
        rest_base.set_query(None);
        rest_base.set_fragment(None);

        let mut websocket = rest_base.clone();
        websocket
            .set_scheme(if rest_base.scheme() == "https" {
                "wss"
            } else {
                "ws"
            })
            .map_err(|_| HaError::Protocol("could not build WebSocket URL".to_owned()))?;
        let websocket_path = format!("{}/api/websocket", rest_base.path().trim_end_matches('/'));
        websocket.set_path(&websocket_path);

        Ok(Self {
            rest_base,
            websocket,
        })
    }

    pub fn websocket_url(&self) -> &str {
        self.websocket.as_str()
    }

    pub fn states_url(&self) -> Url {
        self.api_url("states")
    }

    fn api_url(&self, endpoint: &str) -> Url {
        let mut url = self.rest_base.clone();
        let path = format!("{}/api/{endpoint}", url.path().trim_end_matches('/'));
        url.set_path(&path);
        url
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_plain_host() {
        let endpoint = HaEndpoint::parse("homeassistant.local:8123").unwrap();
        assert_eq!(
            endpoint.states_url().as_str(),
            "http://homeassistant.local:8123/api/states"
        );
        assert_eq!(
            endpoint.websocket_url(),
            "ws://homeassistant.local:8123/api/websocket"
        );
    }

    #[test]
    fn accepts_websocket_url_without_doubling_api_path() {
        let endpoint = HaEndpoint::parse("wss://ha.example/api/websocket/").unwrap();
        assert_eq!(
            endpoint.states_url().as_str(),
            "https://ha.example/api/states"
        );
        assert_eq!(endpoint.websocket_url(), "wss://ha.example/api/websocket");
    }

    #[test]
    fn preserves_subpath() {
        let endpoint = HaEndpoint::parse("http://example.test/ha").unwrap();
        assert_eq!(
            endpoint.websocket_url(),
            "ws://example.test/ha/api/websocket"
        );
        assert_eq!(
            endpoint.states_url().as_str(),
            "http://example.test/ha/api/states"
        );
    }
}
