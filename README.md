<p align="center"><img src="assets/icon-512.png" width="128" alt="Wing 로고"></p>
<h1 align="center">Wing</h1>
<p align="center">말하거나 쓰면, 화면을 보고 대신 눌러 주는 앱.<br>윈도우 · 맥 · 리눅스 · 안드로이드</p>
<p align="center"><a href="https://usewing.pages.dev">usewing.pages.dev</a> · <a href="https://github.com/ilhoon2025/wing/releases/latest">내려받기</a></p>

---

“이 표에서 합계를 구해 맨 아래에 적어 줘”라고 하면 Wing이 화면을 보고, 단추를 찾고, 직접 누르고 씁니다. AI는 이미 쓰고 있는 것을 연결합니다.

## 되는 것

- **리퀴드 글라스 바**: 뒤의 화면이 실시간으로 굴절돼요. 네 기기가 같은 화면과 애니메이션을 써요
- **아무 AI나 연결**: Claude, ChatGPT, Gemini, OpenRouter, Groq와 `…/v1` 주소를 쓰는 모든 서버
- **구독 그대로 쓰기** (컴퓨터): Claude Code, Codex, Gemini CLI, Copilot, Cursor 같은 CLI
- **내 컴퓨터에서 돌리기** (컴퓨터): 받아서 바로 쓰는 로컬 모델. 화면이 밖으로 나가지 않아요
- **말로 시키기**: 컴퓨터에서는 받아쓰기가 기기 안에서 돌아요
- **언제든 멈추기**: 컴퓨터에서는 Esc 두 번, 휴대폰에서는 화면을 만지면 멈춰요. 마우스를 직접 움직이면 손을 떼고 기다려요
- **묻고 하기**: 보내기, 지우기, 결제처럼 되돌리기 어려운 일은 먼저 물어봐요

## 어떻게 움직이나

1. **화면을 글로 먼저 읽어요.** 단추와 칸에 번호를 붙여 AI에게 보내고, 다음부터는 바뀐 곳만 보내요. 그림은 AI가 달라고 하거나 글로 읽을 것이 적을 때만 보내요.
2. **답이 끝나기 전에 시작해요.** AI는 할 일을 여러 단계로 한 번에 적고, Wing은 한 단계가 다 적히는 대로 바로 해요.
3. **내 마우스는 되도록 그대로 둬요.** 접근성 기능으로 단추를 누르고, 안 되는 곳에서만 마우스를 써요. 누른 자리는 주황색 커서로 보여 줘요.
4. **시간이 아니라 화면을 기다려요.** 단추가 나타나거나 글자가 바뀔 때까지 기다렸다가 이어서 해요.
5. **끝났는지 확인해요.** 화면에 결과가 보이는지 보고 나서 끝났다고 말해요.

“이게 뭐야?”처럼 말하면 마우스가 가리키는 곳을 함께 봐요. 단축키를 누르고 있는 동안만 듣게 할 수도 있고, 설정에서 “헤이 윙”으로 부르기를 켤 수도 있어요.

### 다른 AI 채팅에 연결하기 (컴퓨터)

Wing은 MCP 서버이기도 해요. **설정 → 다른 AI 채팅에 연결**에서 쓰는 앱을 켜고 그 앱을 다시 시작하면, 그 채팅에서 “Wing으로 화면 봐 줘”처럼 시킬 수 있어요. 되돌리기 어려운 일은 여기서도 먼저 물어봐요.

Claude 앱 · ChatGPT 앱 · Codex · Claude Code(Paseo 채팅 포함) · Gemini CLI · Antigravity · Cursor · VS Code · Windsurf · Copilot CLI · opencode · Kimi Code · LM Studio

다른 앱에는 **연결 글 복사**로 나온 글을 MCP 설정에 붙여 넣으세요. 웹 브라우저의 claude.ai와 chatgpt.com에는 연결할 수 없어요.

```sh
wing connect                 # 연결할 수 있는 앱 목록
wing connect claude-desktop  # 연결, 끊을 때는 disconnect
wing run "메모장에 장보기 목록 적어 줘"
```

## 설치

| | 파일 | 첫 실행 |
|---|---|---|
| **윈도우** 10·11 | `Wing-windows-x64.exe` | 설치 없이 바로 켜져요. “Windows의 PC 보호”가 뜨면 **추가 정보 → 실행** |
| **맥** 12 이상 | `Wing-mac.dmg` | 응용 프로그램에 끌어 놓고 켜요. 막히면 **시스템 설정 → 개인정보 보호 및 보안 → 그래도 열기**. 그다음 **손쉬운 사용**과 **화면 녹음**을 허용해 주세요 |
| **리눅스** | `Wing-linux-x64.deb` 또는 `.tar.gz` | `sudo apt install ./Wing-linux-x64.deb`. 아니면 압축을 풀고 `./install.sh` |
| **안드로이드** 11 이상 | `Wing-android.apk` | 설치한 뒤 **접근성**에서 Wing을 켜요. 스위치가 회색이면 앱 정보 → ⋮ → **제한된 설정 허용** |

컴퓨터에서는 `Ctrl+Alt+Space`(맥은 `Control+Option+Space`)로 부르고 숨겨요.

## 알아 둘 것

- **리눅스는 X11에서만** 화면을 보고 누를 수 있어요. Wayland 세션에서는 아직 안 돼요.
- 유리 바는 네 기기에서 모두 같아요. 리눅스에서 화면 효과(컴포지터)가 꺼져 있거나 맥에서 화면 녹음을 허용하지 않으면 단색 바로 바뀌어요.
- 맥과 윈도우 파일에는 유료 인증서 서명이 없어서 처음에 경고가 떠요.
- 휴대폰에서는 CLI 구독과 로컬 모델을 쓸 수 없고, 받아쓰기는 휴대폰의 받아쓰기 기능을 써요.
- 인텔 맥에서는 로컬 모델을 쓸 수 없어요.
- AI는 틀릴 수 있어요. 중요한 일은 “묻기”를 켜 두세요.

## 개인정보

화면 그림은 **직접 연결한 AI에게만** 갑니다. Wing의 서버는 없고, 사용 기록도 모으지 않아요. API 키는 운영체제의 키 보관함(윈도우 자격 증명 관리자, 키체인, Secret Service, 안드로이드 키 저장소)에 둡니다. 리눅스에 키 보관함이 없으면 나만 읽을 수 있는 파일에 둡니다. 비밀번호 칸과 비밀번호 관리 앱은 기본으로 건드리지 않아요.

## 직접 짓기

[Rust](https://rustup.rs) 최신판이 필요해요.

```sh
cargo run --release
```

리눅스는 `libasound2-dev libssl-dev pkg-config`를 먼저 설치하세요. 안드로이드는 NDK, `cargo install cargo-ndk`, JDK 17이 필요해요.

```sh
bash android/engine.sh arm64-v8a
cd android && gradle assembleDebug
```

운영체제마다 다른 일은 `src/sys/`에 한 파일씩 있고, 나머지는 네 기기가 함께 씁니다.

## 고마운 곳

일하는 방식은 [BUA Dive](https://github.com/AliSharjeell/BUADive)(MIT, Ali Sharjeel)를 본떴어요. 엔진 코드는 Wing에서 새로 썼어요.

## 라이선스

[MIT](LICENSE). 유리 셰이더는 rust-glass(MIT, `assets/liquid-glass/LICENSE-MIT`), 받아쓰기는 [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx)와 [SenseVoice](https://github.com/FunAudioLLM/SenseVoice), 로컬 모델은 [llama.cpp](https://github.com/ggml-org/llama.cpp)를 씁니다.
