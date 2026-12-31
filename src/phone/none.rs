//! 휴대폰에는 없는 것: 설치된 CLI와 이 기기에서 직접 돌리는 모델.
pub mod cli {
    use crate::ai::Brain;
    use anyhow::{Result, bail};
    use std::path::Path;

    pub fn installed(_: &str) -> bool {
        false
    }

    pub fn helper(_: &str, _: &str, _: &Path, _: bool) -> Result<String> {
        bail!("휴대폰에서는 다른 AI에게 맡길 수 없어요.")
    }

    pub fn connect(_: &str, _: &str, _: &str) -> Result<Box<dyn Brain>> {
        bail!("휴대폰에서는 API 키로 연결해 주세요.")
    }
}

pub mod local {
    use anyhow::{Result, bail};

    pub const GUIDE: &str = "";

    pub struct Model;

    pub fn ours(_: &str) -> Option<Model> {
        None
    }

    pub fn remove(_: Model) {}

    pub struct Server {
        pub base: String,
        pub key: String,
    }

    impl Server {
        pub fn alive(&mut self) -> bool {
            false
        }

        pub fn start(_: &str) -> Result<Self> {
            bail!("휴대폰에서는 모델을 직접 돌릴 수 없어요.")
        }
    }
}
