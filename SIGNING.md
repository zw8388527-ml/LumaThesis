# 独立验证 Windows 更新

0.4.0 起，已安装的客户端内置发布者 Ed25519 公钥。在线、离线、自动和手动频道检查都要先验证 `channel.json.sig`，再解析 `channel.json`。验签使用 [ed25519-dalek 的 verify_strict](https://docs.rs/ed25519-dalek/2.2.0/ed25519_dalek/struct.VerifyingKey.html#method.verify_strict)。公钥不会随频道下载或被频道内容替换。私钥与 GitHub 账户及 CI 分开保管。

公钥为 [SPKI PEM](distribution/release-ed25519.pem)。32 字节原始公钥的 SHA-256 为

```text
e7f2fa463ae8d60f0cec478623c5c4dd8f3823057ce4e2e17c675da77c677b5b
```

首次安装时请从独立可信渠道核对该指纹或发布包摘要。若攻击者可同时替换首次下载的程序与公钥，同一下载页给出的指纹无法提供独立保证。旧版 0.3.x 的更新器只检查 HTTPS、文件摘要和包结构。建议手动核对第一次带签名的发布。0.4.0 客户端仍能读取 0.5.0 的频道和校验摘要。升级到 0.5.0 后，客户端会在激活每份更新前额外核对 Windows EXE 内嵌的签名。

## 验证下载物

已持有可信客户端时执行 `quilltrace plugin verify-update`。成功时返回 `status=verified`、`signature.verified=true`、公钥指纹和版本信息。命令不会安装。更新器限定 GitHub HTTPS 路径，核对序号、文件长度、压缩包及主程序 SHA-256、版本标记及各项清单。安装器按本机记录阻止降级。旧的合法签名可能被重放，签名本身不能证明频道是最新的。

也可下载频道、签名、公钥和对应 ZIP，用 OpenSSL 3 在下载目录独立检查以下各步。下面命令假定文件保留原始 LF 换行。请先确认公钥指纹，再读取验签后的清单。签名为标准 Base64 的 64 字节 Ed25519 签名，消息为原始 UTF-8 频道文件，包含原有空白及结尾。客户端兼容 Git 在 Windows 上将 LF 改为 CRLF 的情况。

```sh
set -e
openssl pkey -pubin -in release-ed25519.pem -outform DER | tail -c 32 | openssl dgst -sha256
openssl base64 -d -in channel.json.sig -out channel.bin
openssl pkeyutl -verify -pubin -inkey release-ed25519.pem -rawin -in channel.json -sigfile channel.bin
cat channel.json
openssl dgst -sha256 QuillTrace-0.10.1-windows-x64.zip
```

最后一行必须与已验签清单内 `editions.web-plugin.sha256` 完全相符。离线使用更新器还需单独传入频道文件的 SHA-256，详见 [Windows 插件](WINDOWS.md)。`plugin check` 和 `Verify.cmd` 仅检查本地包的一致性。

## 发布维护 · Ed25519

在可信的 Unix 签名主机上构建。使用仓库外、权限为 0700 的目录保存原始 32 字节种子，文件权限为 0600。种子文件未加密，须另存加密离线备份。不要把种子放进 Git、分发目录、日志或 Actions 变量。日常构建和测试均不需要私钥。

1. 更新 Cargo 版本，构建并测试目标二进制文件，先按下文为 EXE 签名，再按 [Windows 打包步骤](WINDOWS.md)生成版本化 ZIP 和 LF 格式的频道。核对包内文件及 SHA-256。
2. 将 `KEY_DIR` 指向已有签名目录，`ZIP_SHA256` 设为人工核对过的整个 ZIP 文件的小写摘要。用受信代码生成签名，核对程序返回的公钥指纹。
3. 执行离线验签、完整测试及独立检查。将同一版本的 ZIP、`channel.json` 与 `channel.json.sig` 一次发布，再验证在线频道。

```sh
cargo run --locked --example sign_channel -- --key-dir "$KEY_DIR" sign --sha256 "$ZIP_SHA256"
quilltrace plugin verify-update --channel distribution/channel.json \
  --sha256 "$(shasum -a 256 distribution/channel.json | cut -d' ' -f1)"
cargo test --locked
```

`init` 只用于首次创建新发布者，要求私钥目录和公钥文件均不存在。现有公钥会被编译进程序。密钥遗失或泄露时应停止使用该频道，另行通过可信渠道分发新信任根和核对说明。

## Windows Authenticode 代码签名

从 0.5.0 起，频道包使用独立的 3072 位 RSA 代码签名密钥。公有证书为 [authenticode.pem](distribution/authenticode.pem)，签名摘要使用 SHA-256。证书 DER 字节的 SHA-256 指纹为

```text
79f1969bbab0bba0f651d64270168e0dce839aae29ebcdc184b19a2564d2399d
```

本版为**自签名**，Windows 默认不会信任该身份，SmartScreen 仍可能提示。安装器不导入根证书。DigiCert 的 RFC 3161 时间戳证明签名时间，发布者证书由项目自行签发。详见 [Microsoft 的 Authenticode 时间戳说明](https://learn.microsoft.com/en-us/windows/win32/seccrypto/time-stamping-authenticode-signatures)。

### 检查下载的 EXE

Windows 上的 `cargo test --locked --test update_channel` 会对已验签频道中的 EXE 另外调用 [WinVerifyTrust](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/nf-wintrust-winverifytrust)。只有返回 0 才表示 Windows 信任该签名。针对已通过项目签名和摘要校验的自签名版本，测试也允许明确的 [CERT_E_UNTRUSTEDROOT（0x800B0109）](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-erref/705fb797-2175-4a90-b5a3-3918024b10b8)，这仍表示系统不信任该根证书。其他错误会使测试失败。此检查仅使用本机缓存，不安装证书。Windows 测试日志还会展示 PowerShell 的签名状态与原始说明。

使用另一份已经信任的 0.5.0 客户端运行 `quilltrace plugin verify-authenticode PATH/TO/quilltrace.exe`。该命令只读并在本地重算 PE 摘要、检查 PKCS#7 的签名属性、内容摘要、签名证书、用途和 RSA 签名。通过时 `verified=true` 且 `policy=pinned_leaf`。系统信任状态、证书吊销和时间戳证书链由外部工具独立验证。时间戳属性存在不等于时间戳已核验。更新器还对完整 EXE 和 ZIP 核对 Ed25519 签署的摘要，涵盖 PE 签名通常排除的区域。

在可信的源码目录使用 [osslsigncode](https://github.com/mtrojnar/osslsigncode) 2.16 和 OpenSSL 3 独立检查发布证书和时间戳。请先从可信来源核实上面的指纹。

```sh
openssl x509 -in distribution/authenticode.pem -noout -fingerprint -sha256
bash scripts/authenticode.sh verify /path/to/quilltrace.exe
```

Windows 可在运行下载的程序之前先查看证书。以下 PowerShell 命令不会添加任何信任项。注意用独立渠道核对 ZIP 摘要，再核对签名。

```powershell
$sig = Get-AuthenticodeSignature -LiteralPath .\quilltrace.exe
$sig | Format-List Status,StatusMessage,SignerCertificate,TimeStamperCertificate
$sig.SignerCertificate.GetCertHashString([Security.Cryptography.HashAlgorithmName]::SHA256)
```

### 使用本地签名主机

维护者将 `QUILLTRACE_AUTHENTICODE_DIR` 设为仓库外的绝对路径。RSA 私钥文件为 `windows-signing.key`，目录权限为 0700，文件为 0600。RSA 密钥和 Ed25519 种子均需分开妥善保管，另做离线加密备份。密钥未嵌入 EXE，也不上传 GitHub。仅新建独立发布者时才用 `bash scripts/authenticode.sh init`，它要求私钥目录和公有证书原先不存在。

先构建可信客户端，使用下列顺序为新版本发布。目标 ZIP、签名程序输出文件均须使用新路径。例子以 0.10.1 为例，后续发布必须递增版本号。

```sh
bash scripts/authenticode.sh sign unsigned.exe signed.exe
quilltrace plugin verify-authenticode signed.exe
quilltrace plugin pack --exe signed.exe --output distribution/QuillTrace-0.10.1-windows-x64.zip \
  --channel-output distribution/channel.json
```

脚本默认将签名摘要发送到 [Microsoft SignTool 示例](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool)使用的 DigiCert 时间戳端点，并用本机公共 CA 列表单独验证时间戳链。时间戳失败会停止发布。可用 `QUILLTRACE_TIMESTAMP_URL` 和 `QUILLTRACE_TSA_CA` 指定服务和 CA 文件。签名脚本的 `--offline` 仅适合无时间戳的本地开发测试。发布包的集成测试要求时间戳。完成 EXE 签名和打包后，再按上文签署 Ed25519 频道。

### 换用正式证书

[Windows 签名脚本](scripts/sign-windows.ps1)支持当前用户证书库中由受信 CA 颁发的 RSA 代码签名证书，包括通过 Windows 加密提供程序访问的硬件密钥。需要 PowerShell 7.2+、Windows SDK 的 SignTool 和预先配置的密钥访问权限。脚本通过指纹选证书，SignTool 的 `/sha1` 用于选证书，文件和时间戳的摘要均使用 SHA-256。

1. 核实新证书后，将其公有 PEM 追加到 `distribution/authenticode.pem`，保留现有叶证书。先用旧密钥发布包含两张公有证书的过渡版本。旧客户端只认可内置证书，跳过过渡版本时需通过可信渠道手动升级。
2. 用含新证书的可信程序作校验器。以独立输出文件调用下列命令，提供正式证书的 40 位指纹及绝对路径。签名后会执行 Windows 策略校验、检查时间戳及 QuillTrace 内置证书。
3. 使用签好的文件打包并签署频道，验证新旧客户端升级路径。完成迁移后移除旧叶证书。CI 的普通构建无权使用发布私钥。

```powershell
.\scripts\sign-windows.ps1 -InputExe .\unsigned.exe -OutputExe .\signed.exe `
  -Thumbprint $thumbprint -SignTool $sdkSignTool -Verifier $trustedQuillTrace
```
