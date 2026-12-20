import Shared

// Dannie ID account and contacts UI strings: [English, Русский, Türkçe].
// Other languages come from the suite translation catalogs.
let sharedContactsStrings: [[String]] = [
    ["You signed out of Dannie ID", "Вы вышли из Dannie ID", "Dannie ID oturumunuzu kapattınız"],
    ["Opening login.dannie.cc…", "Открываю login.dannie.cc…", "login.dannie.cc açılıyor…"],
    ["Sign-in timed out. Try again.", "Время ожидания входа истекло. Попробуйте ещё раз.", "Oturum açma zaman aşımına uğradı. Tekrar deneyin."],
    ["Couldn't start the local callback: %@", "Не удалось запустить локальный callback: %@", "Yerel geri çağırma başlatılamadı: %@"],
    ["Signed in · OFF42", "Вход выполнен · OFF42", "Oturum açıldı · OFF42"],
    ["Signed in", "Вход выполнен", "Oturum açıldı"],
    ["You're signed in to OFF42. You can close this tab and return to the app.", "Вы вошли в OFF42. Можете закрыть эту вкладку и вернуться в приложение.", "OFF42'de oturum açtınız. Bu sekmeyi kapatıp uygulamaya dönebilirsiniz."],
    ["Sign-in was canceled or the state didn't match", "Вход отменён или неверный state", "Oturum açma iptal edildi veya state eşleşmedi"],
    ["Couldn't exchange the OIDC code", "Не удалось обменять код OIDC", "OIDC kodu değiştirilemedi"],
    ["Signed in via login.dannie.cc", "Вход выполнен через login.dannie.cc", "login.dannie.cc ile oturum açıldı"],
    ["One sign-in for COM42, mail, calendar, notes and the AI agent", "Один вход для COM42, почты, календаря, заметок и AI-агента", "COM42, e-posta, takvim, notlar ve yapay zekâ asistanı için tek oturum"],
    ["Waiting for sign-in in the browser…", "Ожидание входа в браузере…", "Tarayıcıda oturum açılması bekleniyor…"],
    ["Sign in with login.dannie.cc", "Войти через login.dannie.cc", "login.dannie.cc ile oturum aç"],
    ["Open browser again", "Открыть браузер ещё раз", "Tarayıcıyı yeniden aç"],
    ["The sign-in page opens in your browser (email, phone, ID or Google). The app receives the token automatically after you sign in.", "Страница входа откроется в браузере (email, телефон, ID или Google). После входа приложение получит токен автоматически.", "Oturum açma sayfası tarayıcınızda açılır (e-posta, telefon, ID veya Google). Oturum açtıktan sonra uygulama belirteci otomatik olarak alır."],
    ["Sign Out", "Выйти", "Oturumu Kapat"],
    ["Remove from this Mac…", "Удалить с этого Mac…", "Bu Mac'ten kaldır…"],
    ["Sign out and remove the profile from this Mac?", "Выйти и удалить профиль с этого Mac?", "Oturum kapatılıp profil bu Mac'ten kaldırılsın mı?"],
    ["You'll be signed out of all OFF42 apps on this Mac, and your profile will be removed from the COM42 directory.", "Вы выйдете из всех приложений OFF42 на этом Mac, а профиль будет удалён из каталога COM42.", "Bu Mac'teki tüm OFF42 uygulamalarında oturumunuz kapatılır ve profiliniz COM42 dizininden kaldırılır."],
    ["Copy ID", "Копировать ID", "ID'yi Kopyala"],
    ["ID copied: %@", "ID скопирован: %@", "ID kopyalandı: %@"],
    ["Account & contacts", "Аккаунт и контакты", "Hesap ve kişiler"],
    ["Email:", "Email:", "E-posta:"],
    ["Phone:", "Телефон:", "Telefon:"],
    ["Account & contacts (email, phone, ID)", "Аккаунт и контакты (email, телефон, ID)", "Hesap ve kişiler (e-posta, telefon, ID)"],
    ["Available: COM42 messenger, video calls and the AI agent (as your plan allows).", "Доступны: мессенджер COM42, видеозвонки и AI-агент (в рамках подписки).", "Kullanılabilir: COM42 mesajlaşma, görüntülü aramalar ve yapay zekâ asistanı (planınızın izin verdiği ölçüde)."],
    ["Calls aren't available in your location. All other services work without restrictions.", "Сервис звонков недоступен в вашей локации. Все остальные сервисы работают без ограничений.", "Aramalar bulunduğunuz konumda kullanılamıyor. Diğer tüm hizmetler kısıtlamasız çalışır."],
    ["Sign in to Dannie ID", "Войти в Dannie ID", "Dannie ID'de oturum aç"],
    ["Offline · sign in for AI and COM42", "Офлайн-режим · вход для AI и COM42", "Çevrimdışı · yapay zekâ ve COM42 için oturum açın"],
    ["No access to macOS Contacts", "Нет доступа к Контактам macOS", "macOS Kişiler'e erişim yok"],
    ["Imported from macOS: %d", "Импортировано из macOS: %d", "macOS'ten içe aktarıldı: %d"],
    ["Delete Account…", "Удалить аккаунт…", "Hesabı Sil…"],
]

/// Registers the rows once, the first time an account or contacts store is created.
let sharedContactsStringsRegistered: Void = Localization.register(rows: sharedContactsStrings)
