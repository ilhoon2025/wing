//! API 키를 데스크톱의 키 보관함(GNOME 키링, KWallet …)에 둔다. 보관함이 없는 데스크톱에서는 나만 읽을 수 있는 파일에 둔다.
use anyhow::{Context as _, Result, bail};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;
use zbus::blocking::{Connection, Proxy, connection::Builder};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const NAME: &str = "org.freedesktop.secrets";
const ITEM: &str = "org.freedesktop.Secret.Item";

type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

struct Vault {
    bus: Connection,
    session: OwnedObjectPath,
}

impl Vault {
    fn open() -> Result<Self> {
        // 보관함이 켜지다 멈춘 데스크톱에서 한없이 기다리지 않는다. 비밀번호를 묻는 창은 따로 기다린다
        let bus = Builder::session()?.method_timeout(Duration::from_secs(8)).build()?;
        let p = Proxy::new(&bus, NAME, "/org/freedesktop/secrets", "org.freedesktop.Secret.Service")?;
        let (_, session): (OwnedValue, OwnedObjectPath) = p.call("OpenSession", &("plain", Value::from("")))?;
        drop(p);
        Ok(Self { bus, session })
    }

    fn at<'a>(&'a self, path: &'a str, kind: &'a str) -> Result<Proxy<'a>> {
        Ok(Proxy::new(&self.bus, NAME, path, kind)?)
    }

    fn service(&self) -> Result<Proxy<'_>> {
        self.at("/org/freedesktop/secrets", "org.freedesktop.Secret.Service")
    }

    /// 잠긴 보관함이면 비밀번호를 묻는 창이 뜬다.
    fn prompt(&self, path: &ObjectPath) -> Result<OwnedValue> {
        let p = self.at(path.as_str(), "org.freedesktop.Secret.Prompt")?;
        let mut done = p.receive_signal("Completed")?;
        let _: () = p.call("Prompt", &(""))?;
        let m = done.next().context("보관함이 답하지 않아요")?;
        let (no, v): (bool, OwnedValue) = m.body().deserialize()?;
        if no {
            bail!("키 보관함을 열지 않았어요");
        }
        Ok(v)
    }

    fn unlock(&self, path: &ObjectPath) -> Result<()> {
        let (_, p): (Vec<OwnedObjectPath>, OwnedObjectPath) = self.service()?.call("Unlock", &(vec![path]))?;
        if p.as_str() != "/" {
            self.prompt(&p)?;
        }
        Ok(())
    }

    fn items(&self, id: &str) -> Result<Vec<OwnedObjectPath>> {
        let (mut open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = self.service()?.call("SearchItems", &(HashMap::from([("app", "wing"), ("id", id)])))?;
        for l in locked {
            self.unlock(&l)?;
            open.push(l);
        }
        Ok(open)
    }

    fn get(&self, id: &str) -> Result<Option<String>> {
        let Some(i) = self.items(id)?.into_iter().next() else { return Ok(None) };
        let (s,): (Secret,) = self.at(i.as_str(), ITEM)?.call_method("GetSecret", &(&self.session))?.body().deserialize()?;
        Ok(Some(String::from_utf8_lossy(&s.2).into_owned()))
    }

    fn set(&self, id: &str, value: &str) -> Result<()> {
        if value.is_empty() {
            for i in self.items(id)? {
                let p: OwnedObjectPath = self.at(i.as_str(), ITEM)?.call("Delete", &())?;
                if p.as_str() != "/" {
                    self.prompt(&p)?;
                }
            }
            return Ok(());
        }
        let mut home: OwnedObjectPath = self.service()?.call("ReadAlias", &("default"))?;
        if home.as_str() == "/" {
            let props = HashMap::from([("org.freedesktop.Secret.Collection.Label", Value::from("Default"))]);
            let (c, p): (OwnedObjectPath, OwnedObjectPath) = self.service()?.call("CreateCollection", &(props, "default"))?;
            home = if p.as_str() == "/" { c } else { OwnedObjectPath::try_from(self.prompt(&p)?)? };
        }
        self.unlock(&home)?;
        let props = HashMap::from([("org.freedesktop.Secret.Item.Label", Value::from(format!("Wing {id}"))), ("org.freedesktop.Secret.Item.Attributes", Value::from(HashMap::from([("app", "wing"), ("id", id)])))]);
        let secret = (&self.session, Vec::<u8>::new(), value.as_bytes(), "text/plain");
        let (_, p): (OwnedObjectPath, OwnedObjectPath) = self.at(home.as_str(), "org.freedesktop.Secret.Collection")?.call("CreateItem", &(props, secret, true))?;
        if p.as_str() != "/" {
            self.prompt(&p)?;
        }
        Ok(())
    }
}

fn file(id: &str) -> PathBuf {
    let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    super::config_dir().join("keys").join(safe)
}

pub fn key(id: &str) -> Option<String> {
    let kept = Vault::open().and_then(|v| v.get(id)).ok().flatten();
    kept.or_else(|| std::fs::read_to_string(file(id)).ok()).filter(|k| !k.is_empty())
}

pub fn set_key(id: &str, value: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let (value, at) = (value.trim(), file(id));
    match Vault::open() {
        Ok(v) => {
            v.set(id, value)?;
            let _ = std::fs::remove_file(at);
        }
        Err(_) if value.is_empty() => {
            let _ = std::fs::remove_file(at);
        }
        Err(_) => {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(at.parent().context("폴더")?)?;
            let _ = std::fs::remove_file(&at);
            std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(at)?.write_all(value.as_bytes())?;
        }
    }
    Ok(())
}
