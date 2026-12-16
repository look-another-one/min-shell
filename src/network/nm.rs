//! NetworkManager backend via `nmcli`. Works with wifi.backend = "iwd".
use std::{fs, process::Command};

pub type Res<T> = Result<T, String>;

fn nmcli(args: &[&str]) -> Res<String> {
    let out = Command::new("nmcli")
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .output()
        .map_err(|e| format!("cannot run nmcli: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err
            .lines()
            .next()
            .unwrap_or("nmcli failed")
            .trim_start_matches("Error: ")
            .to_string())
    }
}

/// One value of one field of a saved profile (or device).
fn get(object: &[&str], field: &str) -> String {
    let mut args = vec!["--escape", "no", "-g", field];
    args.extend_from_slice(object);
    nmcli(&args).unwrap_or_default()
}

/// Split a terse (`-t`) line: ':' separates fields, '\' escapes.
fn split(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => fields.last_mut().unwrap().extend(chars.next()),
            ':' => fields.push(String::new()),
            c => fields.last_mut().unwrap().push(c),
        }
    }
    fields
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub uuid: String,
    pub ssid: String,
    pub autoconnect: bool,
}

#[derive(Clone, Debug)]
pub struct Network {
    pub ssid: String,
    pub signal: u8,
    pub freq: u32,
    pub security: String,
    pub in_use: bool,
    pub profile: Option<Profile>,
}

impl Network {
    pub fn is_open(&self) -> bool {
        self.security.is_empty() || self.security == "OWE"
    }
    pub fn is_enterprise(&self) -> bool {
        self.security.contains("802.1X")
    }
    pub fn short_security(&self) -> &str {
        if self.is_open() {
            "Open"
        } else if self.is_enterprise() {
            "802.1X"
        } else if self.security.contains("WPA2") {
            "WPA2"
        } else if self.security.contains("WPA3") {
            "WPA3"
        } else {
            &self.security
        }
    }
    pub fn long_security(&self) -> String {
        match self.short_security() {
            "WPA2" | "WPA3" => format!("{} Personal", self.short_security()),
            "802.1X" => "Enterprise".into(),
            other => other.into(),
        }
    }
    pub fn band(&self) -> &'static str {
        match self.freq {
            0..=2999 => "2.4 GHz",
            3000..=5924 => "5 GHz",
            _ => "6 GHz",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Adapter {
    pub dev: String,
    pub name: String,
    pub connected: bool,
    pub carrier: bool,
    pub speed: Option<u32>,
    pub uuid: Option<String>,
    pub autoconnect: bool,
    pub method: String,
    pub ip: String,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub wifi_on: bool,
    pub wifi_dev: Option<String>,
    pub wifi_ip: String,
    pub networks: Vec<Network>,
    pub adapters: Vec<Adapter>,
}

fn ip4(dev: &str) -> String {
    let all = get(&["device", "show", dev], "IP4.ADDRESS");
    all.split(['|', '\n'])
        .next()
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

fn profiles() -> Res<Vec<Profile>> {
    let list = nmcli(&["-t", "-f", "UUID,TYPE,AUTOCONNECT", "connection", "show"])?;
    Ok(list
        .lines()
        .map(split)
        .filter(|f| f.len() == 3 && f[1] == "802-11-wireless")
        .map(|f| Profile {
            ssid: get(
                &["connection", "show", "uuid", &f[0]],
                "802-11-wireless.ssid",
            ),
            autoconnect: f[2] == "yes",
            uuid: f[0].clone(),
        })
        .collect())
}

fn parse_networks(list: &str, profiles: &[Profile]) -> Vec<Network> {
    let mut nets: Vec<Network> = Vec::new();
    for f in list
        .lines()
        .map(split)
        .filter(|f| f.len() == 5 && !f[4].is_empty())
    {
        let net = Network {
            in_use: f[0] == "*",
            signal: f[1].parse().unwrap_or(0),
            freq: f[2]
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0),
            security: f[3].clone(),
            ssid: f[4].clone(),
            profile: profiles.iter().find(|p| p.ssid == f[4]).cloned(),
        };
        // one row per SSID: the connected AP wins, else the strongest
        match nets.iter_mut().find(|n| n.ssid == net.ssid) {
            Some(old) if (net.in_use, net.signal) > (old.in_use, old.signal) => *old = net,
            Some(_) => {}
            None => nets.push(net),
        }
    }
    nets.sort_by(|a, b| (b.in_use, b.signal).cmp(&(a.in_use, a.signal)));
    nets
}

pub fn snapshot(rescan: bool) -> Res<Snapshot> {
    let mut s = Snapshot {
        wifi_on: nmcli(&["-t", "-f", "WIFI", "radio"])? == "enabled",
        ..Default::default()
    };
    let devices = nmcli(&[
        "-t",
        "-f",
        "DEVICE,TYPE,STATE,CON-UUID,CONNECTION",
        "device",
        "status",
    ])?;
    for f in devices
        .lines()
        .map(split)
        .filter(|f| f.len() == 5 && f[2] != "unmanaged")
    {
        let (dev, connected) = (f[0].clone(), f[2].starts_with("connected"));
        match f[1].as_str() {
            "wifi" if s.wifi_dev.is_none() => {
                if connected {
                    s.wifi_ip = ip4(&dev);
                }
                s.wifi_dev = Some(dev);
            }
            "ethernet" => {
                let sys = |file: &str| {
                    fs::read_to_string(format!("/sys/class/net/{dev}/{file}")).unwrap_or_default()
                };
                let uuid = Some(f[3].clone()).filter(|u| !u.is_empty());
                let profile = |field: &str| {
                    uuid.as_ref()
                        .map(|u| get(&["connection", "show", "uuid", u], field))
                        .unwrap_or_default()
                };
                s.adapters.push(Adapter {
                    name: if f[4].is_empty() {
                        dev.clone()
                    } else {
                        f[4].clone()
                    },
                    carrier: sys("carrier").trim() == "1",
                    speed: sys("speed").trim().parse().ok().filter(|_| connected),
                    autoconnect: profile("connection.autoconnect") == "yes",
                    method: profile("ipv4.method"),
                    ip: if connected { ip4(&dev) } else { String::new() },
                    connected,
                    uuid,
                    dev,
                });
            }
            _ => {}
        }
    }
    if let (true, Some(dev)) = (s.wifi_on, &s.wifi_dev) {
        let scan = if rescan { "yes" } else { "no" };
        let args = [
            "-t",
            "-f",
            "IN-USE,SIGNAL,FREQ,SECURITY,SSID",
            "device",
            "wifi",
            "list",
            "ifname",
            dev,
            "--rescan",
            scan,
        ];
        // a rescan can be refused if one ran a moment ago; fall back to the cache
        let list = nmcli(&args).or_else(|e| {
            if rescan {
                nmcli(&[&args[..args.len() - 1], &["no"]].concat())
            } else {
                Err(e)
            }
        })?;
        s.networks = parse_networks(&list, &profiles()?);
    }
    Ok(s)
}

pub fn set_wifi(on: bool) -> Res<()> {
    nmcli(&["radio", "wifi", if on { "on" } else { "off" }]).map(drop)
}

pub fn up(uuid: &str) -> Res<()> {
    nmcli(&["--wait", "30", "connection", "up", "uuid", uuid]).map(drop)
}

pub fn connect_device(dev: &str) -> Res<()> {
    nmcli(&["--wait", "30", "device", "connect", dev]).map(drop)
}

pub fn disconnect(dev: &str) -> Res<()> {
    nmcli(&["--wait", "15", "device", "disconnect", dev]).map(drop)
}

pub fn set_autoconnect(uuid: &str, on: bool) -> Res<()> {
    nmcli(&[
        "connection",
        "modify",
        "uuid",
        uuid,
        "connection.autoconnect",
        if on { "yes" } else { "no" },
    ])
    .map(drop)
}

/// Delete profiles for `ssid` that did not exist before a failed attempt.
fn cleanup(ssid: &str, before: &[Profile]) {
    for p in profiles().unwrap_or_default() {
        if p.ssid == ssid && !before.iter().any(|b| b.uuid == p.uuid) {
            let _ = nmcli(&["connection", "delete", "uuid", &p.uuid]);
        }
    }
}

/// Join a visible network. `password` is empty for open networks.
pub fn join(net: &Network, password: &str) -> Res<()> {
    if let Some(p) = &net.profile {
        if !password.is_empty() {
            nmcli(&[
                "connection",
                "modify",
                "uuid",
                &p.uuid,
                "802-11-wireless-security.psk",
                password,
            ])?;
        }
        return up(&p.uuid);
    }
    let before = profiles()?;
    let mut args = vec!["--wait", "30", "device", "wifi", "connect", &net.ssid];
    if !password.is_empty() {
        args.extend(["password", password]);
    }
    nmcli(&args)
        .map(drop)
        .inspect_err(|_| cleanup(&net.ssid, &before))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Security {
    Wpa2,
    Wpa3,
    Open,
}

impl Security {
    pub fn label(self) -> &'static str {
        match self {
            Self::Wpa2 => "WPA2 Personal",
            Self::Wpa3 => "WPA3 Personal",
            Self::Open => "Open",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Wpa2 => Self::Wpa3,
            Self::Wpa3 => Self::Open,
            Self::Open => Self::Wpa2,
        }
    }
}

pub fn join_hidden(ssid: &str, security: Security, password: &str) -> Res<()> {
    let before = profiles()?;
    let mut args = vec![
        "connection",
        "add",
        "type",
        "wifi",
        "con-name",
        ssid,
        "ssid",
        ssid,
        "802-11-wireless.hidden",
        "yes",
    ];
    if security != Security::Open {
        let mgmt = if security == Security::Wpa3 {
            "sae"
        } else {
            "wpa-psk"
        };
        args.extend(["wifi-sec.key-mgmt", mgmt, "wifi-sec.psk", password]);
    }
    nmcli(&args)?;
    let new = profiles()?
        .into_iter()
        .find(|p| p.ssid == ssid && !before.iter().any(|b| b.uuid == p.uuid));
    let uuid = new.ok_or("profile was not created")?.uuid;
    up(&uuid).inspect_err(|_| cleanup(ssid, &before))
}

fn qr_escape(s: &str) -> String {
    s.chars()
        .flat_map(|c| "\\;,:\"".contains(c).then_some('\\').into_iter().chain([c]))
        .collect()
}

/// The `WIFI:` string phones understand, and the password if there is one.
pub fn share(net: &Network) -> Res<(String, Option<String>)> {
    let ssid = qr_escape(&net.ssid);
    if net.is_open() {
        return Ok((format!("WIFI:T:nopass;S:{ssid};;"), None));
    }
    if net.is_enterprise() {
        return Err("Enterprise networks cannot be shared".into());
    }
    let uuid = &net
        .profile
        .as_ref()
        .ok_or("No saved profile for this network")?
        .uuid;
    let psk = nmcli(&[
        "-s",
        "--escape",
        "no",
        "-g",
        "802-11-wireless-security.psk",
        "connection",
        "show",
        "uuid",
        uuid,
    ])?;
    if psk.is_empty() {
        return Err("Password is not stored in NetworkManager (saved by iwd only)".into());
    }
    let kind = if net.short_security() == "WPA3" {
        "SAE"
    } else {
        "WPA"
    };
    Ok((
        format!("WIFI:T:{kind};S:{ssid};P:{};;", qr_escape(&psk)),
        Some(psk),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terse_escapes() {
        assert_eq!(split(r"a\:b:c\\d:"), ["a:b", r"c\d", ""]);
    }

    #[test]
    fn dedup_and_order() {
        let list = ":40:2412 MHz:WPA2:Home\n:90:5180 MHz:WPA2:Cafe\n*:30:5180 MHz:WPA2:Home\n:99:2412 MHz::";
        let n = parse_networks(list, &[]);
        assert_eq!(n.len(), 2);
        assert_eq!(
            (n[0].ssid.as_str(), n[0].signal, n[0].band()),
            ("Home", 30, "5 GHz")
        );
    }

    #[test]
    fn qr_special_chars() {
        assert_eq!(qr_escape("a;b:c"), r"a\;b\:c");
    }
}
