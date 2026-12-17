# 独立验证 Windows 更新

0.4.0 起，已安装的客户端内置发布者 Ed25519 公钥。在线、离线、自动和手动频道检查都要先验证 `channel.json.sig`，再解析 `channel.json`。验签使用 [ed25519-dalek 的 verify_strict](https://docs.rs/ed25519-dalek/2.2.0/ed25519_dalek/struct.VerifyingKey.html#method.verify_strict)。公钥不会随频道下载或被频道内容替换。私钥与 GitHub 账户及 CI 分开保管。

公钥为 [SPKI PEM](distribution/release-ed25519.pem)。32 字节原始公钥的 SHA-256 为

```text
e7f2fa463ae8d60f0cec478623c5c4dd8f3823057ce4e2e17c675da77c677b5b
```

首次安装时请从独立可信渠道核对该指纹或发布包摘要。若攻击者可同时替换首次下载的程序与公钥，同一下载页给出的指纹无法提供独立保证。旧版 0.3.x 的更新器只检查 HTTPS、文件摘要和包结构。建议手动核对第一次带签名的发布。这里签署更新清单，未给 EXE 添加 Windows Authenticode 证书。

## 验证下载物

已持有可信客户端时执行 `quilltrace plugin verify-update`。成功时返回 `status=verified`、`signature.verified=true`、公钥指纹和版本信息。命令不会安装。更新器限定 GitHub HTTPS 路径，核对序号、文件长度、压缩包及主程序 SHA-256、版本标记及各项清单。安装器按本机记录阻止降级。旧的合法签名可能被重放，签名本身不能证明频道是最新的。

也可下载频道、签名、公钥和对应 ZIP，用 OpenSSL 3 在下载目录独立检查以下各步。下面命令假定文件保留原始 LF 换行。请先确认公钥指纹，再读取验签后的清单。签名为标准 Base64 的 64 字节 Ed25519 签名，消息为原始 UTF-8 频道文件，包含原有空白及结尾。客户端兼容 Git 在 Windows 上将 LF 改为 CRLF 的情况。

```sh
set -e
openssl pkey -pubin -in release-ed25519.pem -outform DER | tail -c 32 | openssl dgst -sha256
openssl base64 -d -in channel.json.sig -out channel.bin
openssl pkeyutl -verify -pubin -inkey release-ed25519.pem -rawin -in channel.json -sigfile channel.bin
cat channel.json
openssl dgst -sha256 QuillTrace-0.4.0-windows-x64.zip
```

最后一行必须与已验签清单内 `editions.web-plugin.sha256` 完全相符。离线使用更新器还需单独传入频道文件的 SHA-256，详见 [Windows 插件](WINDOWS.md)。`plugin check` 和 `Verify.cmd` 仅检查本地包的一致性。

## 发布维护

在可信的 Unix 签名主机上构建。使用仓库外、权限为 0700 的目录保存原始 32 字节种子，文件权限为 0600。种子文件未加密，须另存加密离线备份。不要把种子放进 Git、分发目录、日志或 Actions 变量。日常构建和测试均不需要私钥。

1. 更新 Cargo 版本，构建并测试目标二进制文件，按 [Windows 打包步骤](WINDOWS.md)生成版本化 ZIP 和 LF 格式的频道。核对包内文件及 SHA-256。
2. 将 `KEY_DIR` 指向已有签名目录，`ZIP_SHA256` 设为人工核对过的整个 ZIP 文件的小写摘要。用受信代码生成签名，核对程序返回的公钥指纹。
3. 执行离线验签、完整测试及独立检查。将同一版本的 ZIP、`channel.json` 与 `channel.json.sig` 一次发布，再验证在线频道。

```sh
cargo run --locked --example sign_channel -- --key-dir "$KEY_DIR" sign --sha256 "$ZIP_SHA256"
quilltrace plugin verify-update --channel distribution/channel.json \
  --sha256 "$(shasum -a 256 distribution/channel.json | cut -d' ' -f1)"
cargo test --locked
```

`init` 只用于首次创建新发布者，要求私钥目录和公钥文件均不存在。现有公钥会被编译进程序。密钥遗失或泄露时应停止使用该频道，另行通过可信渠道分发新信任根和核对说明。
