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
- **Не компилировать на компьютере автора** (слабое железо) и не ставить туда тяжёлые инструменты сборки (VS Build Tools и т. п.).
  Сборка, `cargo clippy`, тесты и `setup.exe` идут в GitHub Actions на `windows-latest`. Локально допустим только лёгкий `cargo fmt`, если он уже установлен.
- Вся логика в Rust, интерфейс тонкий и вызывает команды Tauri.

## Продукт
- Два плана: бесплатный (личные мессенджеры: Telegram, Instagram, Discord, VK, Signal, личный WhatsApp, почта)
  и платный «Бизнес» (бизнес-каналы, команды и операторы, звонки, аналитика). Раздел 8 концепции.
- Проверку плана держать в одном месте (`most-api`, модуль entitlements), а не размазывать по коду.
- Аналитика: на каждое значимое действие писать событие через `EventSink` из `most-analytics` (только метаданные,
  без текста сообщений). Дашборд пока заглушка. Разделы 4.8 и 7.5.
- Палитра интерфейса строго `#44BBA4`, `#E7E5DF`, `#D3D0CB`, `#393E41` (раздел 6.2).

## Сборка для Windows (после MVP, не раньше)
- Установщик `setup.exe` (NSIS), который ставит программу **`Agregator.exe`**.
- В `tauri.conf.json`: `productName: "Agregator"`, `mainBinaryName: "Agregator"`.
- Сборка: `cargo tauri build --bundles nsis` в workflow `build-windows.yml` (tauri-action, `windows-latest`);
  автор скачивает `setup.exe` из артефактов запуска. Подробно: разделы 5.1.1 и 5.1.2 концепции.
