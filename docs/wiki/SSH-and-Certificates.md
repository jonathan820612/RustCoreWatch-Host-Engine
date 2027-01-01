# 🔐 SSH & Certificates

![SSH Host Launcher & Certificate Inspector](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/ssh-certs.png)

Menu location: **`💻 Dev & Work`** → **`🔐 SSH & Certificates`**.

---

## Functions & Features
- **`~/.ssh/config` Host Launcher**:
  - Parses your SSH config hosts (`Host`, `HostName`, `User`, `Port`, `IdentityFile`, `ProxyJump`) cleanly.
  - 1-click **Launch SSH Session** in Terminal (respects Streamer Mode masking when active).
- **SSH Key Manager & Generator**:
  - Inspects existing keys in `%USERPROFILE%\.ssh\`, copies `.pub` keys to clipboard, and generates new **`ed25519`** or **`rsa`** keypairs with custom comments.
- **Windows Certificate Expiry Auditor**:
  - Reads Windows `CurrentUser\My` and `LocalMachine\My` stores natively via `Crypt32.dll`.
  - Highlights **Expired** and **Expiring Soon (`< 30 days`)** TLS, client-auth, and code-signing certificates with thumbprint, issuer, subject, and expiration countdown.
