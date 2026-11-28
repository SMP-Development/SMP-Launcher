# SMP Launcher

Браузер серверов SMP на Rust ([Tauri 2](https://tauri.app)) в стиле сайта
Absolute RP: ночь на Ocean Drive, розовый неон, бирюза, закат над Vice City.
Окно — HTML/CSS/JS из `ui/` без CDN и npm, всё остальное — один `.exe`.

![SMP Launcher со службой-макетом](docs/screenshot.png)

Основа — прежний лаунчер на Python/Tk из
[SMP-Hosted](https://github.com/SMP-Development/SMP-Hosted) (`main`, 3cdabfb).
Сохранено всё, что он умел: ник, вкладки Hosted и «Избранное», добавление по
IP/порту (IPv4 и IPv6), статус «Бан SMP», папка приглашения TLS для чужих
серверов, форма входа и регистрации, журнал ошибок, клавиатура и масштаб.
База избранного — та же SQLite-схема, поэтому старая база открывается как есть.

## Сборка и запуск

Нужны Rust 1.92+ (MSVC) и WebView2 (есть в Windows 10/11).

```powershell
cargo build --release
.\target\release\smp-launcher.exe
```

Без аргументов открывается **макет**: серверы-образцы, база в памяти, без сети
и без игры. Кнопка «Подключиться» показывает форму входа и сразу «завершает»
сеанс. Пароль никуда не уходит.

```text
smp-launcher [--database ПУТЬ] [--host ПРОГРАММА [АРГУМЕНТЫ…]]
```

- `--host` — запустить службу SMP (см. ниже); всё после него — её команда.
- `--database` — путь к базе избранного. По умолчанию с `--host` —
  `%LOCALAPPDATA%\SMP\launcher.sqlite3`.
- `SMP_NICKNAME` — ник по умолчанию, `SMP_CREDENTIALS` — папка приглашения TLS
  для всех серверов (как раньше).

Проверка всей цепочки со службой-макетом на Python:

```powershell
.\target\release\smp-launcher.exe --host python -I bridge\demo_host.py
```

Окно без сборки (для правки вёрстки) — откройте `ui/` любым статическим
сервером: без Tauri `app.js` подставляет те же команды в памяти.

```powershell
python -m http.server 8003 --bind 127.0.0.1 --directory ui
```

Тесты:

```powershell
cargo test
python -I bridge\test_smp_bridge.py
```

`cargo test` также гоняет весь протокол через настоящий процесс
`bridge/demo_host.py`; без Python этот тест пропускается.

## Что делает лаунчер, а что — SMP

Как и прежде, лаунчер — только окно. Каталог Hosted и баны, авторизация,
хеширование пароля, TLS, запуск игры и данные аккаунтов остаются в закрытом
SMP. Лаунчер не ходит в сеть, не хранит пароль, не пишет телеметрию и не
обновляется сам.

Раньше SMP импортировал Python-модуль `smp_launcher_ui` (контракт версии 1).
Теперь окно — отдельная программа, поэтому SMP запускается как **служба**
(`--host`), а лаунчер говорит с ней строками JSON через stdin/stdout.

### Для владельца SMP: подключение за 3 строки

`bridge/smp_bridge.py` превращает существующий backend контракта версии 1 в
такую службу без изменений в нём:

```python
# smp_host.py рядом с backend SMP
import smp_bridge
smp_bridge.run(lambda: ProductionBackend())   # backend.listings(), backend.launch(...)
```

`run()` подменяет модуль `smp_account_ui`, поэтому вызов
`smp_account_ui.credentials(name, enroll)` внутри backend открывает форму входа
в окне лаунчера. Ярлык игры: `smp-launcher.exe --host python -I smp_host.py`.

### Протокол службы, версия 1

Одна строка — один объект JSON в UTF-8. Пароль идёт только по stdin службы.

Лаунчер → служба:

| Сообщение | Ответ |
|---|---|
| `{"id":1,"op":"listings"}` | `{"id":1,"ok":{"hosted":[{"address":"IP:port","name":"…"}],"bans":[{"address":"IP:port"}]}}` |
| `{"id":2,"op":"launch","host":"1.2.3.4","port":7777,"nickname":"…","credentials":"C:\\…" \| null}` | `{"id":2,"ok":{"session":1}}` |
| `{"reply":5,"password":"…","gender":0}` или `{"reply":5,"cancel":true}` | ответ на `credentials` |

Ошибка любого запроса: `{"id":N,"error":"текст для игрока"}`.

Служба → лаунчер (события):

- `{"event":"credentials","req":5,"name":"…","enroll":false}` — нужна форма
  входа (`enroll: true` — регистрация: пароль от 8 символов дважды и пол 1/2).
- `{"event":"exited","session":1,"code":0}` — игра закрылась; можно добавить
  `"error":"…"`. Код не 0 — лаунчер показывает путь к журналу
  `%LOCALAPPDATA%\SMP\launcher.log`.

Если служба завершилась, лаунчер перезапустит её при следующем запросе.
Каталог перед запуском всё равно перепроверяет служба: проверка в окне —
только подсказка игроку.

## Устройство

| Путь | Что там |
|---|---|
| `src/main.rs` | окно, команды для `ui/`, проверка ника, папка приглашения TLS |
| `src/backend.rs` | макет и связь со службой SMP |
| `src/address.rs` | разбор IP и порта (как `addresses.py`) |
| `src/store.rs` | избранное и настройки в SQLite |
| `ui/` | вёрстка, стили и логика окна; `skyline.svg` взят с сайта |
| `bridge/` | мост для backend на Python, служба-макет и тесты |
| `tools/make_icons.py` | рисует `icons/` (нужен Pillow) |

Права на код прежнего лаунчера — [NOTICE-RU.md](NOTICE-RU.md): разбор адресов
перенесён из `addresses.py` по заданию владельца SMP.
