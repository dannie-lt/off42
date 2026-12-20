# OFF42: вход и аккаунт (EML42, COM42, CAL42, NOT42)

Обновлено 2026-12-20. Единственный сервис входа — `dannie-login`, issuer `https://login.dannie.cc/realms/projects`.
В приложениях OFF42 нет собственных форм пароля, email или телефона.

## Как входят приложения для Mac

- Браузерный OIDC Authorization Code + PKCE (S256) по RFC 8252: приложение открывает страницу входа
  login.dannie.cc в браузере и принимает код на временном loopback-адресе `http://localhost:<порт>/callback`.
- Клиент: `client_id=off42`, публичный, PKCE S256, redirect `http://localhost/*` (любой порт loopback).
  В `dannie-login/projects-realm.json` этого клиента нет; его нужно зарегистрировать в realm `projects`, иначе вход
  не завершится. Без входа почта, календарь, заметки и локальные звонки работают.
- Вход по email, телефону E.164 или Dannie ID `DN-XXXXXXXXXX` всегда с паролем на login.dannie.cc.
- «Аккаунт и контакты» (email, телефон, ID) — `kc_action=dncc-passport`; удаление аккаунта —
  `kc_action=zp-delete-account`. Оба открываются в браузере на login.dannie.cc.
- Профиль (`sub`, `dncc_id`, имя, email, телефон и признаки подтверждения, `calls_allowed`) берётся из ID-токена.
  Он хранится в `~/Library/Application Support/OFF42/account.json`, токены — в связке ключей
  (`cc.off42.account`), не в файле. Старые файлы с токенами переносятся в связку при загрузке.
- Выход завершает сессию на login.dannie.cc (`/protocol/openid-connect/logout` с refresh-токеном) и стирает
  локальный профиль.
- Архивный `api.dnn.cc` (dnn-identity) и прямой вход паролем через него удалены из клиента 2026-12-20.

## Каталог COM42 на relay (`server/com42-relay`)

Клиент сообщает relay только `userId` (`sub`), `dnccId` и отображаемое имя, с заголовком
`Authorization: Bearer <access token login.dannie.cc>`. Email и телефон на relay не отправляются.
Решение владельца 2026-12-20: так и остаётся на время тестов. Нынешний relay без email или телефона отвечает на
`sync-dnn` кодом 400, поэтому поиск собеседника по email и телефону в тестах не работает; звонки по ссылке работают.
Relay остаётся в рабочей копии только для тестов.

Relay пока не соответствует правилам входа, его нельзя ни деплоить, ни коммитить в нынешнем виде:
- у него своя система «OFF42 ID» с кодами по email и регистрацией по телефону, свои формы email и телефона и своё
  удаление аккаунта. Всё это нужно убрать: вход и контакты остаются только на login.dannie.cc;
- `/api/users/sync-dnn`, `lookup`, `events` и `call-invite` не проверяют авторизацию. Нужна проверка
  access-токена по JWKS login.dannie.cc и идентификация по паре `(issuer, sub)`;
- `lookup` раскрывает `primaryEmail`;
- нет проверки 19 запрещённых юрисдикций для звонков (признак `calls_allowed` в токене);
- CORS `*`.
