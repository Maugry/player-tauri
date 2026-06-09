use rumqttc::{AsyncClient, Event, LastWill, MqttOptions, Packet, QoS, Transport};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, State};

#[derive(Default)]
pub struct MqttState(pub Mutex<Option<AsyncClient>>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WillCfg {
    pub topic: String,
    pub payload: String,
    pub qos: u8,
    pub retain: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectCfg {
    pub url: String,
    pub client_id: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub subscribe: Vec<String>,
    pub will: Option<WillCfg>,
}

#[derive(Serialize, Clone)]
struct InboundMsg {
    topic: String,
    payload: String,
}
#[derive(Serialize, Clone)]
struct StateMsg {
    connected: bool,
}

fn qos_of(n: u8) -> QoS {
    match n {
        1 => QoS::AtLeastOnce,
        2 => QoS::ExactlyOnce,
        _ => QoS::AtMostOnce,
    }
}

struct ParsedUrl {
    host: String,
    port: u16,
    ws: bool,
    secure: bool,
}

fn url_parse(u: &str) -> Result<ParsedUrl, String> {
    let (scheme, rest) = u.split_once("://").ok_or("bad url")?;
    let ws = scheme.starts_with("ws");
    // Explicit: "ws" itself ends with 's', so don't infer security from a suffix.
    let secure = scheme == "wss" || scheme == "mqtts";
    let hostport = rest.split('/').next().unwrap_or(rest);
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|_| "bad port")?),
        None => (
            hostport.to_string(),
            if secure { 8883 } else { 1883 },
        ),
    };
    Ok(ParsedUrl { host, port, ws, secure })
}

/// Parse ws:// , wss:// , mqtt:// , mqtts:// URLs into MqttOptions.
fn options_from_url(cfg: &ConnectCfg) -> Result<MqttOptions, String> {
    let parsed = url_parse(&cfg.url)?;
    // For websocket transport rumqttc expects the FULL ws URL as the broker "host".
    let mut opts = if parsed.ws {
        let mut o = MqttOptions::new(cfg.client_id.clone(), cfg.url.clone(), parsed.port);
        o.set_transport(if parsed.secure {
            Transport::Wss(Default::default())
        } else {
            Transport::Ws
        });
        o
    } else {
        MqttOptions::new(cfg.client_id.clone(), parsed.host.clone(), parsed.port)
    };
    opts.set_keep_alive(std::time::Duration::from_secs(15));

    if let (Some(u), Some(p)) = (cfg.username.as_ref(), cfg.password.as_ref()) {
        if !u.is_empty() {
            opts.set_credentials(u.clone(), p.clone());
        }
    }
    if let Some(w) = &cfg.will {
        opts.set_last_will(LastWill::new(
            w.topic.clone(),
            w.payload.clone(),
            qos_of(w.qos),
            w.retain,
        ));
    }
    Ok(opts)
}

#[tauri::command]
pub async fn mqtt_connect(
    app: AppHandle,
    state: State<'_, MqttState>,
    cfg: ConnectCfg,
) -> Result<(), String> {
    let opts = options_from_url(&cfg)?;
    let (client, mut eventloop) = AsyncClient::new(opts, 32);
    for t in &cfg.subscribe {
        client
            .subscribe(t, QoS::AtLeastOnce)
            .await
            .map_err(|e| e.to_string())?;
    }
    *state.0.lock().unwrap() = Some(client);

    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            match eventloop.poll().await {
                Ok(Event::Incoming(Packet::Publish(p))) => {
                    let payload = String::from_utf8_lossy(&p.payload).to_string();
                    let _ = app2.emit(
                        "mqtt://message",
                        InboundMsg {
                            topic: p.topic,
                            payload,
                        },
                    );
                }
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    let _ = app2.emit("mqtt://state", StateMsg { connected: true });
                }
                Ok(_) => {}
                Err(_) => {
                    let _ = app2.emit("mqtt://state", StateMsg { connected: false });
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                }
            }
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn mqtt_publish(
    state: State<'_, MqttState>,
    topic: String,
    payload: String,
    qos: u8,
    retain: bool,
) -> Result<(), String> {
    let client = { state.0.lock().unwrap().clone() };
    match client {
        Some(c) => c
            .publish(topic, qos_of(qos), retain, payload.into_bytes())
            .await
            .map_err(|e| e.to_string()),
        None => Err("not connected".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ws_url() {
        let p = url_parse("ws://cms.example.local:49001").unwrap();
        assert_eq!(p.host, "cms.example.local");
        assert_eq!(p.port, 49001);
        assert!(p.ws && !p.secure);
    }
    #[test]
    fn parses_native_mqtt_url() {
        let p = url_parse("mqtt://broker.local:1883").unwrap();
        assert_eq!(p.host, "broker.local");
        assert_eq!(p.port, 1883);
        assert!(!p.ws);
    }
    #[test]
    fn defaults_secure_port() {
        let p = url_parse("mqtts://broker.local").unwrap();
        assert_eq!(p.port, 8883);
        assert!(p.secure);
    }
}
