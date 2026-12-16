# Как работать с ПК: актуальный EXE и git

## Где что лежит
- Репозиторий: `github.com/dozyFJ/Vinteria`. Актуальный код в ветке `main`. Ветка `ui-light-tracks` совпадает с ней (рабочая ветка Claude).
- Проект на ПК: `C:\Users\ADMIN\Desktop\Vinteria`. Сборки: `target\release\`.
- Данные программы (настройки, список проектов, `vst3_dirs.txt`) лежат рядом с EXE в `target\release\`.

## Получить актуальную версию
Вариант 1. Собрать у себя:
```
cd C:\Users\ADMIN\Desktop\Vinteria
git checkout main
git pull
cargo build --release
```
Готовый файл: `target\release\VinteriaDaw.exe`. Закрой программу перед сборкой, иначе файл занят.

Вариант 2. Готовый EXE от Claude. Claude присылает его в чат и кладёт на ПК под уникальным именем, например `VinteriaDaw.vst2.exe`. Запускай именно этот файл. Если открыть `VinteriaDaw.exe` или старый ярлык, это может быть старая сборка.

Проверка версии: в Настройках внизу должен быть раздел «Плагины VST3».

## Отправить свои правки в git
```
git add -A
git commit -m "что изменил"
git pull --rebase origin main
git push origin main
```
Перед правкой сделай `git pull`, чтобы не затереть чужое. Если `pull` ругается на конфликт, не удаляй файлы, а пришли Claude текст ошибки.

## Правила для Claude (как он работает)
- После каждого изменения: коммит, пуш (в `ui-light-tracks`, затем влив в `main`), сборка Windows EXE, отправка в чат и установка на ПК.
- Установка на ПК идёт через device-bridge: `device_commit_files` с `fileUuid` и `devicePath`. Сначала в файл с уникальным именем, потом поверх `VinteriaDaw.exe` с `force: true`. Но только если пользователь разрешил заменить его EXE.
- Новое имя EXE каждый раз, перед отправкой проверять, что файл существует.
- `device_bash` на ПК может не работать (мало места на диске). Тогда хэши и команды на ПК недоступны, всё делается через bridge.
- Ничего не удалять на ПК без `device_request_delete_permission`.
- Папка `C:\Users\ADMIN\Desktop\Aos` только для чтения.

## Сборка (на стороне Claude)
- Отладочная: `cargo build` (проверка и скриншоты в тестовом окружении).
- Windows с Linux: `cargo build --release --target x86_64-pc-windows-gnu -Zbuild-std=std,panic_unwind`, линкер `x86_64-w64-mingw32-gcc`.
- Проверить загрузку реального VST-плагина на Linux нельзя. Проверка идёт только сборками на ПК.
