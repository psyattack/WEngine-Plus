<p align="center">
  <img src="assets/logo.svg" alt="Иконка WEngine-Plus" width="120" height="120">
</p>

<h1 align="center">WEngine-Plus</h1>

<p align="center">Браузер Мастерской Steam, загрузчик и набор инструментов внутри Wallpaper Engine — на базе небольшого локального демона-помощника.</p>

<p align="center">
  <a href="https://github.com/psyattack/WEngine-Plus/releases/latest"><img alt="Последний релиз" src="https://img.shields.io/github/v/release/psyattack/WEngine-Plus"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/releases"><img alt="Загрузки" src="https://img.shields.io/github/downloads/psyattack/WEngine-Plus/total"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/psyattack/WEngine-Plus/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="Лицензия: MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/releases/latest"><img alt="Платформа" src="https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D6"></a>
  <a href="#требования"><img alt="Поддерживаемая версия Wallpaper Engine" src="https://img.shields.io/badge/Wallpaper%20Engine-2.9.23-0078D6"></a>
</p>

<p align="center">
  <a href="README.md">English</a>
  ·
  <strong>Русский</strong>
  ·
  <a href="README.zh.md">简体中文</a>
</p>

> [!WARNING]
> WEngine-Plus изменяет файлы интерфейса Wallpaper Engine и загружает контент из Мастерской Steam.
> Wallpaper Engine и Steam — товарные знаки соответствующих владельцев; проект не связан с Valve
> Corporation. Используйте его на свой риск, как указано в лицензии.

## Обзор

WEngine-Plus — комплексное расширение работы с Мастерской в Wallpaper Engine. Оверлей
(`frontend/wengine-plus.js`) подключается одной строкой-хуком в конец исходного `scripts.js` и
общается с локальным демоном-помощником (`wengine-helper.exe`), написанным на Rust. Демон ходит в
Мастерскую Steam по HTTPS, скачивает контент через DepotDownloaderMod, распаковывает пакеты сцен
через RePKG, ведёт локальную базу метаданных и управляет сессиями Steam и аккаунтами для загрузки.
Клиент Steam при этом не нужен.

```mermaid
flowchart LR
    subgraph UI ["Интерфейс Wallpaper Engine (CEF, http://wpx.internal)"]
        Overlay["Оверлей wengine-plus.js<br/>фильтры, диалоги, виджет обновлений"]
        Bridge["Мост WengineHelper<br/>fetch + токен X-Wengine-Client"]
    end

    subgraph Helper ["wengine-helper.exe (127.0.0.1:43196)"]
        Router["HTTP API и защита origin/токена"]
        Steam["Клиент Steam и парсер"]
        Auth["Авторизация Steam и аккаунты"]
        Meta["metadata.json"]
        Jobs["Загрузки (DepotDownloaderMod)<br/>распаковка (RePKG)"]
        Updater["Обновление из GitHub Releases"]
    end

    Overlay --> Bridge
    Bridge <-->|REST JSON| Router
    Router --> Steam
    Router --> Auth
    Router --> Meta
    Router --> Jobs
    Router --> Updater
```

## Возможности

* **Полноценный браузер Мастерской внутри Wallpaper Engine** — поиск, сортировка, страницы авторов
  и постраничная навигация; данные отдаёт помощник, а не встроенная страница Steam.
* **Коллекции** — просмотр коллекций Мастерской Wallpaper Engine, открытие коллекции со списком обоев
  (с загрузкой и деталями) и переход к коллекциям обоев из панели деталей. В открытой коллекции
  есть поиск, сортировка и фильтры по типу, рейтингу и установленным обоям; выбранная страница
  сохраняется при переключении вкладок.
* **Настройки WEngine+ в шапке** — шестерёнка сразу слева от версии WEngine+ открывает сессию
  Steam, аккаунты загрузок и настройку плагинов.
* **Трёхпозиционные фильтры** — каждый фильтр переключается по кругу: выключен → включён → исключён.
  Для «Установленных» и «Мастерской» состояние хранится отдельно; в просмотре автора фильтры
  работают по тем же тегам, а поиск охватывает весь каталог автора.
* **Загрузка в один клик** — прогресс прямо на карточке обоев, перебор аккаунтов и отмена.
* **Распаковка сцен** — RePKG извлекает содержимое `.pkg` для одной или нескольких выбранных обоев.
* **Офлайн-метаданные** — установленные обои сохраняют размер, даты, рейтинг, автора и теги в
  `metadata.json`.
* **Вход в Steam без клиента Steam** — QR-код, логин и пароль, cookie или системный аккаунт.
* **Аккаунты для загрузки** — свой аккаунт, встроенный пул или анонимный доступ.
* **Безопасное удаление** — обои, применённые к монитору, защищены, а пути ограничены известными
  папками обоев.
* **Самообновление** — проверка GitHub Releases, контроль целостности загрузки и повторное
  применение патча.
* **Три языка интерфейса** — английский, русский и упрощённый китайский.

## Требования

- **Windows 10 / 11 (x64)**
- **Wallpaper Engine 2.9.23**, установленный через Steam — единственная версия, на которой
  WEngine-Plus разрабатывается и проверяется. На других версиях всё, скорее всего, тоже будет
  работать, но это не гарантируется.
- **.NET Runtime 8 или новее** — необязательно: помощник скачает переносимую среду .NET, если
  совместимой системной среды нет.
- Доступ в интернет для Steam и для загрузки инструментов помощника.

## Установка

1. Скачайте и распакуйте `WEngine-Plus-v<version>-Windows-x64.zip` из
   [**последнего релиза**](https://github.com/psyattack/WEngine-Plus/releases/latest).
2. Запустите извлечённый `wengine-helper.exe`. Он находит Wallpaper Engine, копирует себя в
   `<Wallpaper Engine>\ui\dist\scripts\wengine-helper.exe`, один раз создаёт `scripts.js.bak`,
   дописывает в `scripts.js` строку-загрузчик оверлея, записывает `wengine-plus.js` с
   индивидуальным токеном API и запускает демон.
3. Запустите Wallpaper Engine как обычно и откройте раздел «Мастерская». Помощник стартует вместе с
   интерфейсом и завершается при его закрытии.

> [!NOTE]
> Wallpaper Engine сам загружает патченный хук. Если помощник не запущен, оверлей запустит его по
> требованию — вручную запускать ничего не нужно.

### Ключи командной строки

| Ключ | Действие |
|---|---|
| без ключей | Интерактивная установка: проверяет цель, устанавливает, создаёт резервную копию, применяет патч и ждёт нажатия Enter, если открыл собственное консольное окно |
| `--silent`, `-s` | Тихая установка: закрывает Wallpaper Engine, патчит, устанавливает, перезапускает игру и завершается |
| `--daemon`, `-d` | Режим демона: локальный API на порту `43196` |
| `--uninstall`, `-u` | Восстанавливает исходный интерфейс и удаляет данные помощника; вместе с `--silent` — без вопросов |

### Для разработчиков

Нужны стабильный Rust для Windows, Node.js для проверки синтаксиса оверлея и компилятор ресурсов
Windows SDK (`rc.exe`), который использует `build.rs`.

```powershell
cargo build --release                        # target\release\wengine-helper.exe
cargo check --all-targets                    # статические проверки
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
node --check frontend/wengine-plus.js

cargo run -- --daemon                        # запуск локального API
cargo run -- --silent                        # тихая установка в реальную инсталляцию
cargo run                                    # интерактивный установщик
```

Карта модулей, соглашения и процесс ревью описаны в [CONTRIBUTING.md](CONTRIBUTING.md).

> [!WARNING]
> Патч привязан к сборке интерфейса Wallpaper Engine. Установщик предупреждает, если обнаруженная
> версия в `version.json` отличается от `2.9.23`. Если после обновления Wallpaper Engine оверлей
> перестал появляться, запустите установщик последней версии WEngine-Plus.

## Обновление и удаление

Виджет версии в заголовке Wallpaper Engine проверяет GitHub Releases. При обновлении скачивается
архив релиза, проверяется его целостность, помощник заменяется, установщик запускается в тихом
режиме, а интерфейс перезапускается, чтобы применить патч. Можно также распаковать скачанный архив
релиза и запустить исполняемый файл вручную: сессии, аккаунты и метаданные сохраняются.

Для удаления закройте Wallpaper Engine и запустите `wengine-helper.exe --uninstall` (`--silent` —
без вопросов). Деинсталлятор удаляет строку-загрузчик или восстанавливает `scripts.js.bak`, а затем
удаляет оверлей, токен, метаданные, сессии, аккаунты, лог, плагины, переносимую среду .NET и сам
исполняемый файл.

## Конфигурация и данные

Всё хранится в папке скриптов Wallpaper Engine:
**`<Wallpaper Engine>\ui\dist\scripts\`**.

| Файл / папка | Содержимое |
|---|---|
| `scripts.js` | Исходный интерфейс Wallpaper Engine плюс одна строка-загрузчик оверлея |
| `scripts.js.bak` | Резервная копия исходного скрипта |
| `wengine-plus.js` | Runtime-оверлей WEngine-Plus |
| `wengine-token` | Индивидуальный токен локального API |
| `metadata.json` | Локальные метаданные Мастерской для установленных обоев |
| `steam_session.json` | Сохранённая веб-сессия Steam |
| `download_accounts.json` | Сохранённые аккаунты для загрузки (пароли не записываются на диск) |
| `wengine-helper.log` | Лог демона с лимитом 8 МиБ |
| `plugins/` | Автоматически скачанные DepotDownloaderMod и RePKG |
| `dotnet/` | Переносимая среда .NET, только если системной нет |

Локальный API слушает только `127.0.0.1:43196` и требует индивидуальный токен на всех маршрутах,
кроме `GET /api/ping`. Полный контракт — в [docs/API.md](docs/API.md).

## Локализация

- Стандартные строки Wallpaper Engine (сортировки, значения фильтров, теги, общие кнопки) берутся
  из его собственных словарей `locale/ui_*.json`.
- Строки WEngine-Plus живут в пространстве `ui_wep_*` в `frontend/wengine-plus.js` с полными
  таблицами `en-us`, `ru-ru` и `zh-chs`. Любой другой язык получает английский текст по каждому
  ключу.
- Язык следует настройке **Настройки → Общие → Язык** в Wallpaper Engine и меняется без перезапуска.
  Теги Мастерской переводятся только для отображения; в Steam всегда уходит исходный английский тег.

## Лицензия

Проект распространяется по [лицензии MIT](LICENSE). Сторонние компоненты —
в [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Благодарности

- **Инструмент загрузки:** [DepotDownloaderMod](https://github.com/SteamAutoCracks/DepotDownloaderMod)
- **Распаковщик пакетов:** [RePKG](https://github.com/notscuffed/repkg)

Оба инструмента скачиваются во время работы и не входят в поставку WEngine-Plus; действуют их
собственные лицензии.

## Поддержка и участие

- **Ошибки и предложения:** создайте issue на
  [**GitHub Issues**](https://github.com/psyattack/WEngine-Plus/issues/new/choose). Укажите версию
  WEngine-Plus, версию Wallpaper Engine, `winver`, шаги воспроизведения и относящиеся к делу строки
  лога без секретов.
- **Вопросы и решение проблем:** см. [docs/FAQ.md](docs/FAQ.md).
- **Участие в разработке:** сборка, правила оверлея и процесс ревью — в
  [CONTRIBUTING.md](CONTRIBUTING.md); нормы общения — в [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- **Безопасность:** сообщайте приватно, как описано в [SECURITY.md](SECURITY.md).
- **Документация:** полная карта документов и их зон ответственности — в
  [docs/README.md](docs/README.md).

Соблюдайте условия использования Steam и права авторов; не распространяйте скачанный контент.
