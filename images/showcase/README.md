# Website & GitHub Showcase Images

This folder is the **single upload spot** for screenshots displayed on both **GitHub** and **[rustcorewatch.com](https://rustcorewatch.com)**. You never need to upload screenshots twice.

## 1. Replace Core Screenshots (`images/`)
To update the main Dashboard cover, theme presets, or Custom Installer Builder preview, replace these files directly inside the parent **`images/`** folder (keep the exact filenames):

- `dashboard-cover.jpg` — Blossom Pulse (default Dashboard cover & GitHub README hero)
- `theme-cyberpunk-neon.jpg` — Cyberpunk Neon theme preset
- `theme-daylight-slate.jpg` — Frosted Slate theme preset
- `theme-synthwave-sunset.jpg` — Synthwave Sunset theme preset
- `custom-installer-builder.png` — Interactive Custom Installer Builder GUI

## 2. Add Extra Module Screenshots (`images/showcase/`)
Drop any **`.png`**, **`.jpg`**, **`.jpeg`**, or **`.webp`** file right into **`images/showcase/`**.
The website automatically creates a new tab in the **"See RustCoreWatch in action"** switcher using the filename as the label:

- `thermal-lab.png` → **Thermal Lab**
- `rgb-studio.png` → **RGB Studio**
- `lan-mesh.jpg` → **LAN Mesh**
- `opnsense-router.png` → **OPNsense Router**

## Automatic Sync
Whenever you push or upload an image under **`images/`** to the **`main`** branch, GitHub Actions (`.github/workflows/sync-site-images.yml`) automatically triggers a Cloudflare Workers rebuild for **`https://rustcorewatch.com`**, pulling the latest images into the live site.
