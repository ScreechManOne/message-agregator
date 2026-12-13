# CLAUDE.md — правила работы с проектом Agregator («Мост»)

Десктопный агрегатор почты и мессенджеров. Полная концепция: [docs/CONCEPT.md](docs/CONCEPT.md).

## Язык
- Общение с автором, документация, заметки и сообщения коммитов: на русском.
- Код, имена crate, идентификаторы и комментарии в коде: на английском.

## Где что лежит
- **Код и документация для участников:** этот репозиторий, `D:\coding\Agregator`
  (GitHub: ScreechManOne/message-agregator). Рабочая ветка пока `claude/project-thread-00jiyw`.
- **Личные заметки о разработке** (решения, дневник, дорожная карта, идеи, исследования):
  хранилище Obsidian, папка `D:\Obsidian\Storage\Claude Storage\Agregator`. В репозиторий их не класть.

## Заметки в Obsidian
- Структура: `00 - MOC (Map of Content).md`, `01 - Concept/`, `02 - Decisions/` (ADR `NNNN Название.md`),
  `03 - Messengers/` (одна заметка на сервис), `04 - DevLog/` (`ГГГГ-ММ-ДД.md`), `05 - Releases/`,
  `06 - Roadmap.md`, `07 - Ideas.md`.
- Каждая заметка с frontmatter (`type`, `date`, `tags: [agregator, ...]`), ссылки через `[[wikilinks]]`.
- Новую заметку добавлять в MOC. После рабочего дня дописывать дневник.
- `docs/CONCEPT.md` главный; при его изменении обновлять копию `01 - Concept/Концепция «Мост».md`.
- Принятые решения из `02 - Decisions/` копировать в `docs/decisions/`, когда они важны участникам.

## Git
- Перед `git push` спрашивать автора.
- Коммиты в стиле Conventional Commits (`feat:`, `fix:`, `docs:`, `chore:`), описание на русском.
- Ничего не удалять и не перезаписывать в рабочей папке без согласия автора.

## Стек и соглашения
- Rust (Cargo workspace), Tauri 2, matrix-rust-sdk, Tuwunel, axum + tokio + sqlx; интерфейс на SolidJS + TypeScript.
- Структура монорепозитория: раздел 10.1 концепции (`crates/`, `apps/desktop/`, `deploy/`, `design/`, `docs/`).
- Перед коммитом Rust-кода: `cargo fmt --all`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`.
- Вся логика в Rust, интерфейс тонкий и вызывает команды Tauri.

## Сборка для Windows (после MVP, не раньше)
- Установщик `setup.exe` (NSIS), который ставит программу **`Agregator.exe`**.
- В `tauri.conf.json`: `productName: "Agregator"`, `mainBinaryName: "Agregator"`.
- Сборка: `cargo tauri build --bundles nsis`. Подробно: раздел 5.1.1 концепции.
