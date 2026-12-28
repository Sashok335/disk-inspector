<p align="center"><img src="src-tauri/icons/icon.png" width="84" height="84" alt="Иконка Disk Inspector" /></p>

<h1 align="center">Disk Inspector</h1>

<p align="center">Визуальный анализатор дисков и приложений для Windows</p>

<p align="center">
  <a href="https://github.com/Sashok335/disk-inspector/releases/download/v1.1.0/Disk-Inspector-1.1.0-Windows-x64.exe"><strong>Скачать v1.1.0 для Windows x64</strong></a>
  · <a href="https://github.com/Sashok335/disk-inspector/releases/download/v1.1.0/Disk-Inspector-1.1.0-Windows-x64.zip">ZIP-архив</a>
  · <a href="https://github.com/Sashok335/disk-inspector/releases">Все релизы</a>
  · <a href="docs/guide.md">Руководство</a>
</p>

![Хранилище Disk Inspector. Карта файлов, сводка диска и сведения о выбранном объекте](docs/screenshots/storage.png)

Disk Inspector показывает, куда уходит место на диске, какие файлы связаны с программами и как объём меняется от скана к скану. Сканер использует метаданные файлов. Индекс отчётов, настройки защиты и журнал очистки хранятся на устройстве.

## Что умеет

| Раздел | Что в нём можно сделать |
| --- | --- |
| **Хранилище** | Просканировать диск или папку, найти крупные объекты на карте, раскрыть категорию и открыть путь в Проводнике. |
| **Поиск** | Найти файлы и папки во всех последних отчётах по имени или расширению и перейти к объекту. Совпадения появляются по мере поиска. |
| **Сравнение** | Сопоставить два скана одной папки или диска и увидеть, что выросло, уменьшилось, появилось или исчезло. |
| **Приложения и игры** | Посмотреть классические программы и пакеты Windows, измерить известные папки, открыть штатный деинсталлятор и найти установки Steam, Epic Games, Minecraft, HoYoPlay, Riot и отдельных игр Battle.net. |
| **Очистка** | Собрать файлы в очередь, защитить рабочие папки, переместить выбранное в Корзину Windows и посмотреть результат в журнале. |
| **Настройки** | Выбрать одну из семи тем или системное оформление, настроить анимацию, выбрать круговую диаграмму или карту из блоков и включить частичный перескан NTFS. |

<details>
<summary>Светлая тема и игровые библиотеки</summary>

![Тот же экран хранилища в светлой теме «Бумага»](docs/screenshots/paper.png)

![Игровые библиотеки Steam и Epic Games с размером и источником замера](docs/screenshots/games.png)

</details>

## Запуск

1. Скачай `.exe` или ZIP-архив Windows x64 из [последнего релиза](https://github.com/Sashok335/disk-inspector/releases/latest).
2. Запусти скачанный `.exe`. Если скачал ZIP, распакуй его и открой `Disk Inspector.exe`.
3. Выбери диск или папку и запусти сканирование.

Интерфейс использует [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). Подробности про размер на диске, приложения, защиту папок и занятые файлы есть в [руководстве](docs/guide.md).

## Разработка

**Rust · Tauri 2 · React · TypeScript · SQLite**

Для запуска и сборки на Windows установи Node.js, Rust и [инструменты Tauri](https://v2.tauri.app/start/prerequisites/#windows). Затем запусти проект в PowerShell.

```powershell
npm ci
npm run tauri dev
```

Для браузерного просмотра с демо-данными подойдёт `npm run dev`. Команда `npm run tauri build -- --no-bundle` собирает переносимый `.exe` в `src-tauri/target/release/`.

## История

Версии **v0.1.0–v1.1.0** доступны в [релизах](https://github.com/Sashok335/disk-inspector/releases). В [журнале изменений](CHANGELOG.md) указаны даты и содержание каждого выпуска. Ранние коммиты восстановлены из сохранённых архивов исходников, по одному снимку на версию. Дата каждого коммита соответствует времени своего архива.
