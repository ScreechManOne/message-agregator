# Серверная часть «Моста» (Docker Compose)

Одна команда поднимает свой Matrix-сервер с мостами к мессенджерам.

| Сервис | Что делает |
| --- | --- |
| `caddy` | Обратный прокси, автоматический HTTPS. Единственный сервис, у которого есть порт наружу: **443**. |
| `tuwunel` | Matrix-сервер (Rust). Хранит данные во встроенной RocksDB. Федерация выключена. |
| `postgres` | Базы мостов и Мост-API. Только во внутренней сети, наружу не опубликован. |
| `mautrix-telegram`, `mautrix-whatsapp`, `mautrix-discord`, `mautrix-slack` | Мосты mautrix (Telegram, WhatsApp, Slack на bridgev2, Discord на прежнем формате), подключены к Tuwunel как application services. Это отдельные Docker-образы, их код сюда не копируется. |
| `most-email-bridge` | Почтовый мост (Matrix application service, крейт `most-email-bridge`). Письма ящиков превращаются в комнаты: одна ветка переписки, одна комната. Образ собирается из этого репозитория при первом запуске `setup.sh`. |
| `most-api` | Мост-API: аккаунты, подключение мессенджеров (через мосты), планы. Собирается из исходников (`crates/most-api/Dockerfile`), Caddy отдаёт его по `/api`. При регистрации создаёт Matrix-пользователя по токену регистрации. Ключ шифрования `MOST_API_SECRET_KEY` создаёт `setup.sh`, его нельзя терять. |

Сети: `frontend` (только Caddy), `backend` (внутренняя, без выхода в интернет: Tuwunel, PostgreSQL, мосты, Caddy), `egress` (выход в интернет, нужен только мостам и почтовому коннектору).

## Установка

Нужны Linux-сервер с Docker и плагином Compose, домен, у которого A-запись указывает на сервер, и открытый порт 443.

```bash
git clone https://github.com/ScreechManOne/message-agregator.git
cd message-agregator/deploy
./setup.sh --domain matrix.ваш-домен.example \
  --telegram-api-id 123456 --telegram-api-hash abcdef...   # Telegram по желанию
```

`setup.sh` создаёт `.env`, генерирует все пароли и токены, готовит конфиги мостов и регистрации в `data/`, скачивает образы и запускает стек. Повторный запуск безопасен: секреты и конфиги не перезаписываются.

Ключи `api_id` и `api_hash` для Telegram берутся на https://my.telegram.org/apps (по одной паре на сервер). Без них мост Telegram не запускается, остальные работают.

После запуска:

1. Зарегистрируйте в клиенте пользователя `admin` (или имя из `BRIDGE_ADMIN_USER`), токен регистрации лежит в `.env` (`REGISTRATION_TOKEN`).
2. Создав нужные аккаунты, поставьте `ALLOW_REGISTRATION=false` в `.env` и выполните `docker compose up -d`.

Домен нельзя менять после первого запуска (Tuwunel запоминает `server_name`).

## Импорт чатов, истории и контактов

После входа в мессенджер мост сам создаёт комнаты для существующих чатов и записывает в них последние сообщения (настройки `backfill` и `network` в шаблонах `config/bridges/`). Пока идёт импорт, мост сообщает состояние `BACKFILLING`, приложение показывает «Подгружаем чаты и историю».

- Начальный объём: до 100 сообщений на чат (Discord: 100 в личных, 50 в каналах), Telegram создаёт до 50 чатов, WhatsApp до 100 и просит у телефона полную историю.
- Чтобы старая переписка не засчитывалась как непрочитанная, мост действует от имени пользователя (double puppeting через токен appservice, непересекающееся пространство имён в `registration.yaml.tmpl`) и сразу отмечает старые чаты прочитанными.
- Контакты приложение берёт у моста запросом `GET /_matrix/provision/v3/contacts` (WhatsApp и Telegram; Slack и Discord список контактов не отдают).
- На уже работающем сервере: `bash scripts/tune-bridge-config.sh`, затем `docker compose restart tuwunel mautrix-telegram mautrix-whatsapp mautrix-discord mautrix-slack` (Tuwunel перечитывает регистрацию appservice только при перезапуске).

## Что где лежит

- `.env` (не в git): настройки и секреты. Образец: `.env.example`.
- `data/` (не в git): готовые конфиги мостов `data/mautrix-*/config.yaml`, регистрации `data/appservices/*.yaml`.
- `config/`: шаблоны, из которых `setup.sh` всё собирает. Заменяются метки `@@ИМЯ@@`.
- Тома Docker: `tuwunel_db`, `postgres_data`, `caddy_data`.

Мосты сами дописывают недостающие настройки в свой `config.yaml` при первом старте.

## Контракты для остальных пакетов

- Имена сервисов во внутренней сети: `tuwunel:6167`, `postgres:5432`, `mautrix-telegram:29317`, `mautrix-whatsapp:29318`, `mautrix-discord:29334`, `mautrix-slack:29335`, `most-email-bridge:29336`.
- Provisioning API мостов (шаги входа bridgev2; мост Discord пока на прежнем формате, у него `/_matrix/provision/v1`, не bridgev2) доступен на порту моста по пути `/_matrix/provision/`. Секрет: `*_PROVISIONING_SECRET` в `.env`.
- Базы PostgreSQL: `mautrix_telegram`, `mautrix_whatsapp`, `mautrix_discord`, `mautrix_slack`, `most`, `most_email`, у каждой своя роль; пароль для `most`: `PG_MOST_PASSWORD`. База `most_email` создаётся и на уже работающем сервере: `setup.sh` досоздаёт её при запуске.
- Боты мостов: `@telegrambot`, `@whatsappbot`, `@discordbot`, `@slackbot`, `@emailbot`; пользователи: `@telegram_*`, `@whatsapp_*`, `@email_*` и так далее.
- Почтовый мост: provisioning API в формате bridgev2 на `http://most-email-bridge:29336/_matrix/provision/v3/` (секрет `EMAIL_PROVISIONING_SECRET`, параметр `user_id`). Шаги входа: `app_password` (адрес и пароль приложения, серверы IMAP/SMTP определяются сами), а при настроенных ключах ещё `oauth_google` и `oauth_microsoft`. Комнаты несут состояние `m.bridge` с `protocol.id = email`. Приглашение в комнату приходит от `@emailbot`, клиент должен принимать его сам. Из интернета через Caddy доступен только путь `/_most/email/oauth/callback`.

## Почтовый мост

- Письма ящика приходят по IMAP IDLE. Каждая ветка (по `Message-ID`, `In-Reply-To`, `References`) получает свою комнату, отправители становятся пользователями-призраками `@email_<адрес>`, вложения кладутся в Matrix как медиа, HTML-версия письма загружается файлом и ссылка на неё лежит в `dev.most.email.html_mxc` события.
- Сообщение владельца в комнате уходит по SMTP от его адреса как ответ в той же ветке (с `In-Reply-To` и `References`). Файлы уходят вложениями.
- Пароли приложений хранятся зашифрованными (ChaCha20-Poly1305) ключом `EMAIL_SECRET_KEY` из `.env`. **Сохраните `.env`**: без этого ключа все ящики придётся подключать заново.
- Серверы IMAP/SMTP вводит пользователь, поэтому мост отказывается подключаться к частным адресам (защита от SSRF): `localhost`, `10.*`, `172.16-31.*`, `192.168.*`, `169.254.*`.
- Вход через Gmail и Outlook (OAuth) выключен, пока не заданы `EMAIL_PUBLIC_URL`, `OAUTH_GOOGLE_*` или `OAUTH_MICROSOFT_*` в `.env`. Адрес возврата: `<EMAIL_PUBLIC_URL>/_most/email/oauth/callback`.
- События аналитики (метаданные, без текста) пишутся в базу `most`, если задать `EMAIL_ANALYTICS_DATABASE_URL`.

## Проверка и CI

```bash
export COMPOSE_FILE=docker-compose.yml:docker-compose.ci.yml   # Caddy по HTTP, без сертификатов
./setup.sh --domain localhost --no-start
docker compose up -d --wait
./scripts/smoke-test.sh
```

Smoke-тест проверяет, что контейнеры здоровы, Caddy проксирует Matrix, каждый запущенный мост отвечает Tuwunel на `appservice ping` и его бот зарегистрирован, наружу опубликован только порт 443 у Caddy, внутренняя сеть закрыта. В CI это задание `deploy-check` (`.github/workflows/deploy-check.yml`). Реальные аккаунты мессенджеров не нужны.

## Обновление и копии

```bash
docker compose pull && docker compose up -d
```

Перед обновлением Tuwunel закладывается до 30 минут на миграцию базы, не прерывайте её. Сохранять нужно тома `tuwunel_db` и `postgres_data` и каталог `data/`.

## Безопасность

- В репозитории нет ни доменов, ни адресов серверов, ни секретов: всё генерируется на вашем сервере.
- `docker compose` не публикует PostgreSQL и порты мостов.
- Шифрование мостов выключено (Tuwunel и мосты без E2BE); включение обсуждается отдельно.

## Версии мостов

Образы закреплены на версиях, по исходникам которых сверены шаги входа и поля медиа (`crates/most-bridges`, `most-core::timeline`):

| Мост | Версия | Что сверено |
|---|---|---|
| mautrix-telegram | v0.2611.0 | потоки входа `phone`, `qr`, `bot`, `manual`; флаги `fi.mau.telegram.round_message`, `fi.mau.telegram.gif`, `fi.mau.gif` |
| mautrix-whatsapp | v0.2611.0 | потоки `qr`, `phone` |
| mautrix-slack | v0.2611.0 | потоки `email`, `token`, `app` |
| mautrix-discord | v0.7.7 | старый provisioning `/_matrix/provision/v1`: `login/qr` (WebSocket), `login/token`, `ping`, `logout` |

Чтобы обновить мост: поменяйте тег в `.env`, прочитайте `login.go` (или `provisioning.go` у Discord) нового тега, обновите таблицу в тесте `flow_ids_exist_in_the_pinned_bridges` и только потом `docker compose pull`.
