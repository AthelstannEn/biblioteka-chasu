# Пакет winget

Ідентифікатор: `AthelstannEn.BibliotekaChasu`. Маніфести генерує [`tools/winget-manifest.ps1`](../../tools/winget-manifest.ps1):
- version;
- installer (Inno Setup, x64, для користувача й для всіх);
- опис українською (за замовчуванням) і англійською.

Генерує їх реліз у GitHub Actions: архів `winget-manifests-<версія>.zip` прикріплюється до чернетки релізу.

## Як подати новий випуск

1. Опублікуйте чернетку релізу на GitHub (інакше посилання на інсталятор у маніфесті не працює).
2. Розпакуйте `winget-manifests-<версія>.zip` і перевірте:
   ```powershell
   winget validate --manifest .\winget-manifests
   ```
3. Подайте pull request до [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs) у теку `manifests/a/AthelstannEn/BibliotekaChasu/<версія>/`, вручну або через [wingetcreate](https://github.com/microsoft/winget-create):
   ```powershell
   wingetcreate submit .\winget-manifests
   ```
4. Автоматика winget-pkgs:
   - перевірить маніфест;
   - завантажить інсталятор і звірить SHA-256;
   - просканує інсталятор антивірусом;
   - встановить програму в чистій Windows.

   Після злиття працює `winget install AthelstannEn.BibliotekaChasu`.

## Зауваги

- `License` у маніфесті береться з параметра `-License`, за замовчуванням `Proprietary`: у репозиторію поки немає файлу ліцензії.
- Непідписаний інсталятор winget приймає, але SmartScreen однаково попереджатиме, доки не буде підпису коду (див. SECURITY.md).
- Інсталятор ставиться без прав адміністратора (`/CURRENTUSER`). Варіант `--scope machine` (`/ALLUSERS`) сам просить підвищення й додає правило брандмауера.
