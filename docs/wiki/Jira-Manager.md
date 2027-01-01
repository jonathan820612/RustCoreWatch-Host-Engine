# 📋 Jira Manager

![Jira Manager](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/jira-manager.png)

Menu location: **`💻 Dev & Work`** → **`📋 Jira Manager`**.

---

## Functions & Features
- **Jira Cloud & Data Center Support**: Authenticates via your site URL, email/username, and API token / PAT encrypted at rest with Windows **DPAPI** (`CryptProtectData`).
- **Assigned Issues & Quick JQL Presets**: Load issues assigned to you, filter with 1-click **Quick JQL Presets** (`My Open`, `Updated Recently`, `High Priority`, `Current Sprint`), or run custom JQL queries with priority/status badges.
- **Rich Issue Detail Inspector**: View full issue metadata, **Linked Issues**, **Activity / History**, and **Attachments** (with upload & download/viewer support).
- **Issue Actions**:
  - **Assign to Me** in 1 click
  - **Transition Status** (`To Do → In Progress → Done`, using live workflow transitions from Jira)
  - **Create Subtasks** directly under any parent issue
  - **Post Comments** & **Upload Attachments** directly on any issue
  - **Log Work Time** (`30m`, `2h`, etc.)
  - **Create New Issue** (Project, Issue Type, Summary, Description)
  - Open issue directly in your browser.
