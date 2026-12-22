#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Lang {
    Ru,
    #[default]
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Ru => "ru",
            Lang::En => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        match code.to_ascii_lowercase().get(..2)? {
            "ru" | "be" | "uk" | "kk" => Some(Lang::Ru),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    pub fn system() -> Lang {
        if let Some(l) = std::env::var("GLINT_LANG").ok().and_then(|v| Lang::from_code(&v)) {
            return l;
        }
        for tag in rune::system_languages() {
            if let Some(l) = Lang::from_code(&tag) {
                return l;
            }
        }
        for var in ["LC_ALL", "LANG"] {
            if let Some(l) = std::env::var(var).ok().and_then(|v| Lang::from_code(&v)) {
                return l;
            }
        }
        Lang::En
    }

    pub fn tracks(self, n: usize) -> String {
        let count = group_digits(n as u64, self);
        match self {
            Lang::En => format!("{count} {}", if n == 1 { "track" } else { "tracks" }),
            Lang::Ru => format!("{count} {}", plural_ru(n, "трек", "трека", "треков")),
        }
    }

    pub fn duration(self, secs: u64) -> String {
        let (h, m) = (secs / 3600, (secs / 60) % 60);
        match (self, h) {
            (Lang::En, 0) => format!("{m} min"),
            (Lang::En, _) => format!("{h} h {m:02} min"),
            (Lang::Ru, 0) => format!("{m} мин"),
            (Lang::Ru, _) => format!("{h} ч {m:02} мин"),
        }
    }

    pub fn approx_size(self, bytes: u64) -> String {
        let mb = bytes as f64 / (1024.0 * 1024.0);
        if mb >= 1024.0 {
            let gb = mb / 1024.0;
            let gb = decimal(self, gb);
            match self {
                Lang::En => format!("~{gb} GB"),
                Lang::Ru => format!("~{gb} ГБ"),
            }
        } else {
            let mb = mb.round().max(1.0) as u64;
            match self {
                Lang::En => format!("~{mb} MB"),
                Lang::Ru => format!("~{mb} МБ"),
            }
        }
    }

    pub fn month(self, n: u32) -> &'static str {
        const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        const RU: [&str; 12] = ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];
        let i = (n.max(1) as usize).min(12) - 1;
        match self {
            Lang::En => EN[i],
            Lang::Ru => RU[i],
        }
    }
}

fn decimal(lang: Lang, n: f64) -> String {
    let dec = rune::locale::DecimalSymbols::from_locale(lang.code()).decimal;
    let text = format!("{n:.1}");
    text.replace('.', &dec.to_string())
}

pub fn group_digits(n: u64, lang: Lang) -> String {
    let symbols = rune::locale::DecimalSymbols::from_locale(lang.code());
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 * 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(symbols.grouping.unwrap_or(' '));
        }
        out.push(c);
    }
    out
}

pub fn release_date(date: &str, lang: Lang) -> String {
    let date = date.trim();
    let Some(head) = date.get(..10) else { return date.to_owned() };
    let mut parts = head.split('-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else { return date.to_owned() };
    let (Ok(y), Ok(m), Ok(d)) = (y.parse::<u32>(), m.parse::<u32>(), d.parse::<u32>()) else { return date.to_owned() };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return date.to_owned();
    }
    format!("{d} {} {y}", lang.month(m))
}

fn plural_ru(n: usize, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    let (m10, m100) = (n % 10, n % 100);
    if m10 == 1 && m100 != 11 {
        one
    } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
        few
    } else {
        many
    }
}

macro_rules! strings {
    ($($id:ident => $en:literal, $ru:literal;)*) => {
        #[allow(dead_code)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum S { $($id),* }
        impl S {
            pub fn get(self, lang: Lang) -> &'static str {
                match (self, lang) { $( (S::$id, Lang::En) => $en, (S::$id, Lang::Ru) => $ru, )* }
            }
        }
    };
}

strings! {
    Home => "Home", "Главная";
    Explore => "Explore", "Обзор";
    Forward => "Forward", "Вперёд";
    ScrollPrev => "Previous", "Предыдущие";
    ScrollNext => "Next", "Следующие";
    Search => "Search", "Поиск";
    Liked => "Liked", "Мне нравится";
    Settings => "Settings", "Настройки";
    OfflineShort => "Offline", "Нет сети";
    BackToPlayer => "Back to player", "Вернуться к плееру";
    FindSetting => "Search", "Поиск";
    Account => "Account", "Аккаунт";
    AboutApp => "About", "О приложении";
    Queue => "Queue", "Очередь";
    UpNext => "Up next", "Далее";
    Lyrics => "Lyrics", "Текст";
    Back => "Back", "Назад";
    Close => "Close", "Закрыть";
    Share => "Share", "Поделиться";
    Cancel => "Cancel", "Отмена";
    Save => "Save", "Сохранить";
    Create => "Create", "Создать";
    NewPlaylist => "New playlist", "Новый плейлист";
    PlaylistName => "Playlist name", "Название плейлиста";
    PlaylistCreated => "Playlist created", "Плейлист создан";
    AddToPlaylist => "Add to playlist", "Добавить в плейлист";
    AddedToPlaylist => "Added to", "Добавлено в";
    AlreadyInPlaylist => "Already in", "Уже в";
    RemoveFromPlaylist => "Remove from playlist", "Убрать из плейлиста";
    RemovedFromPlaylist => "Removed from the playlist", "Убрано из плейлиста";
    Rename => "Rename", "Переименовать";
    RenamePlaylist => "Rename playlist", "Переименовать плейлист";
    PlaylistRenamed => "Playlist renamed", "Плейлист переименован";
    DeletePlaylist => "Delete playlist", "Удалить плейлист";
    DeletePlaylistNote => "The playlist will be deleted on all devices. You can't undo this.", "Плейлист удалится на всех устройствах. Восстановить его не получится.";
    PlaylistDeleted => "Playlist deleted", "Плейлист удалён";
    NoOwnPlaylists => "No playlists of your own yet", "Своих плейлистов пока нет";
    Play => "Play", "Слушать";
    Pause => "Pause", "Пауза";
    Shuffle => "Shuffle", "Вперемешку";
    Repeat => "Repeat", "Повтор";
    Next => "Next track", "Следующий трек";
    Previous => "Previous track", "Предыдущий трек";
    Like => "Like", "Нравится";
    Unlike => "Remove from Liked", "Убрать из «Мне нравится»";
    Dislike => "Dislike", "Не нравится";
    Disliked => "Hidden from recommendations", "Скрыто из рекомендаций";
    Profile => "Profile", "Профиль";
    ShelfPersonal => "Made for you", "Для вас";
    ShelfEditorial => "Fresh picks", "Подборки";
    ShelfNew => "New releases", "Новые релизы";
    ShelfChart => "Chart", "Чарт";
    Nothing => "Nothing here yet", "Здесь пока пусто";
    Retry => "Try again", "Повторить";
    SearchHint => "Search", "Поиск";
    Tracks => "Tracks", "Треки";
    Albums => "Albums", "Альбомы";
    Artists => "Artists", "Исполнители";
    Playlists => "Playlists", "Плейлисты";
    NoResults => "No results", "Ничего не найдено";
    ShowingFor => "Showing results for “{}”", "Результаты по запросу «{}»";
    TopResult => "Top result", "Лучший результат";
    ShowAll => "All", "Все";
    Track => "Track", "Трек";
    LikedTracks => "Liked tracks", "Мне нравится";
    MonthlyListeners => "Monthly listeners", "Слушателей в месяц";
    ListenersMonth => "Listeners this month", "Слушателей за месяц";
    ListenersMore => "more than in the 30 days before", "больше, чем за предыдущие 30 дней";
    ListenersFewer => "fewer than in the 30 days before", "меньше, чем за предыдущие 30 дней";
    ListenersBy => "", "На";
    SheetCredits => "Credits", "Участники";
    ArtistPhotos => "Photos", "Фотографии";
    Label => "Label", "Лейбл";
    Labels => "Labels", "Лейблы";
    LikesCount => "Likes", "Нравится";
    FromRelease => "From the release", "Из релиза";
    ListenersPerMonth => "listeners a month", "слушателей за месяц";
    RecentSearches => "Recent", "Недавнее";
    ListeningHistory => "Listening history", "История прослушиваний";
    Download => "Download", "Скачать";
    DownloadAll => "Download all", "Скачать всё";
    DownloadConfirm => "Download all tracks?", "Скачать все треки?";
    DownloadQuality => "Download quality", "Качество скачивания";
    DeleteDownload => "Delete download", "Удалить скачанное";
    DeleteDownloadConfirm => "Delete downloaded track?", "Удалить скачанный трек?";
    DeleteDownloadNote => "The downloaded file will be removed from this device.", "Скачанный файл удалится с этого устройства.";
    DeleteDownloadsConfirm => "Delete downloaded tracks?", "Удалить скачанные треки?";
    DeleteDownloadsNote => "The downloaded files will be removed from this device.", "Скачанные файлы удалятся с этого устройства.";
    DownloadDeleted => "Download removed", "Скачанное удалено";
    DownloadDeleteFailed => "Couldn't delete the file. Try again.", "Не удалось удалить файл. Попробуйте ещё раз.";
    DownloadInProgress => "Downloading", "Скачивается";
    DownloadDone => "Downloaded", "Скачано";
    DownloadFailed => "Download failed", "Не удалось скачать";
    DlWhyOffline => "No internet connection", "Нет подключения к интернету";
    DlWhyUnavailable => "Track isn't available for download", "Трек недоступен для скачивания";
    DlWhyRegion => "Not available in your region", "Недоступен в вашем регионе";
    DlWhySignIn => "Sign in again to download tracks", "Войдите в аккаунт заново, чтобы скачивать треки";
    DlWhyStorage => "Couldn't save the file to disk", "Не удалось сохранить файл на диск";
    DlWhyService => "Yandex Music is busy, try again later", "Яндекс Музыка перегружена, попробуйте позже";
    ClearHistory => "Clear", "Очистить";
    Forget => "Remove from history", "Удалить из истории";
    AddToCollection => "Add to collection", "Добавить в коллекцию";
    RemoveFromCollection => "Remove from collection", "Убрать из коллекции";
    AddedToCollection => "Added to your collection", "Добавлено в коллекцию";
    RemovedFromCollection => "Removed from your collection", "Убрано из коллекции";
    LinkCopied => "Link copied", "Ссылка скопирована";
    Details => "Details", "Подробнее";
    AboutTrack => "About track", "О треке";
    AboutAlbum => "About album", "Об альбоме";
    AboutPlaylist => "About playlist", "О плейлисте";
    AboutArtist => "About artist", "Об исполнителе";
    SupportArtist => "Support artist", "Поддержать исполнителя";
    ArtistLinks => "Links", "Ссылки";
    WaveByTrack => "My Wave by track", "Моя волна по треку";
    WaveByArtist => "My Wave by artist", "Моя волна по исполнителю";
    WaveByRelease => "My Wave by release", "Моя волна по релизу";
    WaveByCollection => "My Wave by collection", "Моя волна по коллекции";
    ByTrack => "By track", "По треку";
    ByArtist => "By artist", "По исполнителю";
    ByRelease => "By release", "По релизу";
    MoreWaves => "More waves", "Другие волны";
    StageLook => "Player appearance", "Внешний вид плеера";
    StageReset => "Reset", "Сбросить";
    StageBack => "Background & style", "Фон и оформление";
    Listen => "Listen", "Слушать";
    Pin => "Pin", "Закрепить";
    Pinned => "Pinned to sidebar", "Закреплено в панели";
    Unpin => "Unpin", "Открепить";
    Unpinned => "Unpinned", "Откреплено";
    ShowLyrics => "Show lyrics", "Показать текст песни";
    DownloadManager => "Downloads", "Загрузки";
    OpenDownloads => "Open downloads folder", "Открыть папку загрузок";
    ClearDownloadHistory => "Clear", "Очистить";
    DownloadHistoryCleared => "Download history cleared", "История загрузок очищена";
    DownloadAllLiked => "Download Liked", "Скачать «Мне нравится»";
    LyricAlign => "Alignment", "Выравнивание";
    AlignLeft => "Left", "Слева";
    AlignCenter => "Centre", "По центру";
    AlignRight => "Right", "Справа";
    LyricText => "Lyrics", "Текст песни";
    LyricSize => "Size", "Размер";
    SizeSmall => "Small", "Мелкий";
    SizeMedium => "Medium", "Средний";
    SizeLarge => "Large", "Крупный";
    SearchCollection => "Search", "Поиск";
    Collection => "Collection", "Коллекция";
    Resume => "Resume", "Продолжить";
    CopyTitle => "Copy title", "Скопировать название";
    TitleCopied => "Title copied", "Название скопировано";
    CopyLink => "Copy link", "Скопировать ссылку";
    OpenInYandexMusic => "Open in Yandex Music", "Открыть в Яндекс Музыке";
    Explicit => "Explicit", "Ненормативная лексика";
    ExplicitHint => "Contains explicit language", "Содержит ненормативную лексику";
    CleanLoaded => "Uncensored version loaded", "Включена версия без цензуры";
    PlayAllNext => "Play next", "Играть следующими";
    PopularTracks => "Popular tracks", "Популярные треки";
    AllTracks => "All tracks", "Все треки";
    All => "All", "Все";
    SetGeneral => "General", "Основные";
    SetAppearance => "Appearance", "Оформление";
    SetGraphics => "Effects & motion", "Эффекты и анимации";
    SetSystem => "System", "Система";
    SetPlayer => "Player", "Плеер";
    SetLyrics => "Lyrics", "Текст песни";
    Year => "Year", "Год";
    Genre => "Genre", "Жанр";
    Genres => "Genres", "Жанры";
    Duration => "Duration", "Длительность";
    ReleaseDate => "Release date", "Дата релиза";
    Description => "Description", "Описание";
    NoLyricsShort => "No lyrics", "Нет текста";
    Discography => "Discography", "Дискография";
    SimilarArtists => "Similar artists", "Похожие исполнители";
    WaveTitle => "My Wave", "Моя волна";
    HistoryShort => "History", "История";
    WaveOnYour => "On your wave", "Моя волна";
    WaveFavorite => "Favorite", "Любимое";
    WaveDiscover => "Discover", "Незнакомое";
    WavePopular => "Popular", "Популярное";
    WaveEnergetic => "Energetic", "Бодрое";
    WaveCalm => "Calm", "Спокойное";
    WaveFun => "Fun", "Весёлое";
    WaveSad => "Sad", "Грустное";
    WaveWork => "Focus", "Фон для работы";
    WaveNoWords => "Wordless", "Без слов";
    WaveRussian => "Russian", "Русский";
    WaveForeign => "Foreign", "Иностранный";
    NowPlaying => "Now playing", "Сейчас играет";
    NoLyrics => "No lyrics for this track yet", "Для этого трека пока нет текста";
    Instrumental => "Instrumental", "Инструментал";
    PlayNext => "Play next", "Играть следующим";
    AddToQueue => "Add to end of queue", "Добавить в конец очереди";
    RemoveFromQueue => "Remove from queue", "Убрать из очереди";
    GoToAlbum => "Go to album", "Перейти к альбому";
    GoToArtist => "Go to artist", "Перейти к исполнителю";
    QueueEmpty => "The queue is empty", "Очередь пуста";
    QueueCleared => "Queue cleared", "Очередь очищена";
    Welcome => "Sign in to Glint", "Вход в Glint";
    LoginHint => "Sign in on Yandex and paste the page URL below", "Войдите в Яндексе и вставьте адрес страницы ниже";
    TokenReady => "Token detected", "Токен распознан";
    OpenYandex => "Open Yandex", "Открыть Яндекс";
    CopyLoginLink => "Copy link", "Скопировать ссылку";
    Paste => "Paste", "Вставить";
    TokenHint => "Paste the redirect URL or token", "Вставьте ссылку или токен";
    ShowToken => "Show token", "Показать токен";
    HideToken => "Hide token", "Скрыть токен";
    SignIn => "Sign in", "Войти";
    SigningIn => "Signing in…", "Выполняется вход…";
    BadToken => "Couldn't read the token. Copy the full address from the browser after signing in.", "Не удалось прочитать токен. Скопируйте адрес из браузера целиком после входа.";
    TokenRejected => "Yandex didn't accept this token. Sign in again and paste the new address.", "Яндекс не принял этот токен. Войдите заново и вставьте новый адрес.";
    PrivacyNote => "Encrypted on this device and sent only to Yandex.", "Токен шифруется на устройстве и отправляется только на серверы Яндекса.";
    PrivacyNoteFile => "Stored in a private file and sent only to Yandex.", "Токен хранится в приватном файле и отправляется только на серверы Яндекса.";
    SignOut => "Sign out", "Выйти";
    Theme => "Theme", "Тема";
    ThemeDark => "Dark", "Тёмная";
    ThemeLight => "Light", "Светлая";
    ThemeSystem => "Auto", "Система";
    ThemeOled => "OLED", "OLED";
    Accent => "Accent colour", "Цвет акцента";
    AccentAdaptive => "From cover", "В цвет обложки";
    Effects => "Dynamic background", "Динамический фон";
    Butterflies => "Butterflies on Home", "Бабочки на Главной";
    ButterflyCount => "Butterfly count", "Количество бабочек";
    ReduceMotion => "Reduce animations", "Уменьшить анимации";
    Language => "Language", "Язык";
    Quality => "Audio quality", "Качество звука";
    QualitySaver => "Saver", "Экономия";
    QualityBalanced => "Balanced", "Баланс";
    QualityBest => "Best", "Лучшее";
    QualityMax => "Max", "Макс.";
    QualityNow => "Playing", "Сейчас";
    QualityMaxForTrack => "Max for track", "Максимум для трека";
    Kbps => "kbps", "кбит/с";
    PlayerLayout => "Layout", "Макет";
    PlayerLayoutAuto => "Auto", "Авто";
    PlayerLayoutCompact => "Compact", "Компакт";
    PlayerLayoutComfortable => "Standard", "Стандарт";
    PlayerLayoutCover => "Cover", "Обложка";
    Equalizer => "Equaliser", "Эквалайзер";
    EqEnabled => "Enable equaliser", "Включить эквалайзер";
    EqReset => "Reset", "Сбросить";
    TrayIcon => "Tray icon", "Значок в трее";
    CloseToTray => "Close to tray", "Закрывать в трей";
    TrayShow => "Open Glint", "Открыть Glint";
    TrayPause => "Pause", "Пауза";
    TrayNothing => "Nothing is playing", "Ничего не играет";
    CacheImages => "Cover images", "Обложки";
    CacheAudio => "Downloaded audio", "Скачанное аудио";
    CacheMetadata => "Track metadata", "Метаданные треков";
    AboutText => "Unofficial Yandex Music client", "Неофициальный клиент Яндекс Музыки";
    Offline => "No connection to Yandex Music. Check your internet and try again.", "Нет связи с Яндекс Музыкой. Проверьте интернет и попробуйте снова.";
    NotAvailable => "This track isn't available in your region", "Этот трек недоступен в вашем регионе";
    PlaybackFailed => "Couldn't play this track. Try again or skip to the next one.", "Не удалось включить трек. Попробуйте ещё раз или переключитесь на следующий.";
    NoAudioDevice => "No audio output device found. Check your headphones or speakers.", "Не найдено устройство вывода звука. Проверьте наушники или динамики.";
    SignedOut => "You signed out", "Вы вышли из аккаунта";
    QueuedToast => "Added to the end of the queue", "Добавлено в конец очереди";
    PlayNextToast => "Will play next", "Сыграет следующим";
    Album => "Album", "Альбом";
    Single => "Single", "Сингл";
    Compilation => "Compilation", "Сборник";
    SortBy => "Sort", "Сортировка";
    SortOriginal => "In order", "По порядку";
    SortRecent => "Recently added", "Сначала недавние";
    SortTitle => "By title", "По названию";
    SortNameAsc => "A to Z", "По алфавиту";
    SortNameDesc => "Z to A", "От Я до А";
    SortArtist => "By artist", "По исполнителю";
    SortAlbum => "By album", "По альбому";
    SortMostTracks => "Most tracks", "Больше треков";
    SortLongest => "Longest first", "Сначала длинные";
    SortShortest => "Shortest first", "Сначала короткие";
    SortNewest => "Newest first", "Сначала новые";
    SortOldest => "Oldest first", "Сначала старые";
    ShowKinds => "Show", "Показывать";
    KindAll => "Everything", "Всё";
    KindSingles => "Singles and EPs", "Синглы и EP";
    KindCompilations => "Compilations", "Сборники";
    NoneOfKind => "Nothing of this kind", "Таких релизов нет";
    Playlist => "Playlist", "Плейлист";
    Artist => "Artist", "Исполнитель";
    Plus => "Plus", "Плюс";
    More => "More", "Ещё";
    Mute => "Mute", "Без звука";
    Volume => "Volume", "Громкость";
    Flat => "Flat", "Ровно";
    BassBoost => "Bass boost", "Больше баса";
    Vocal => "Vocal", "Вокал";
    Bright => "Bright", "Яркий";
    ClearSearch => "Clear", "Очистить";
    Updates => "Updates", "Обновления";
    AutoUpdate => "Check when Glint starts", "Проверять при запуске";
    CheckNow => "Check now", "Проверить";
    UpdateChecking => "Checking…", "Проверка…";
    UpToDate => "You have the latest version", "У вас последняя версия";
    UpdateAvailable => "Update available:", "Доступно обновление:";
    UpdateReady => "Ready to restart:", "Готово к перезапуску:";
    UpdateDownloaded => "Update downloaded:", "Обновление скачано:";
    UpdateInstallApk => "Install update", "Установить обновление";
    UpdateInstall => "Update and restart", "Обновить и перезапустить";
    UpdateDownload => "Download update", "Скачать обновление";
    UpdateRestart => "Restart to update", "Перезапустить";
    UpdateReleasePage => "Release page", "Страница релиза";
    UpdateDownloading => "Downloading", "Загрузка";
    UpdateVerifying => "Verifying…", "Проверка…";
    UpdateInstalling => "Installing…", "Установка…";
    UpdateMenuSub => "New version available", "Доступна новая версия";
    UpdateReadySub => "Downloaded and ready to restart", "Скачано и готово к перезапуску";
    UpdateShort => "Update", "Обновление";
    UpdateFailed => "Couldn't install the update. Try again or download it from GitHub.", "Не удалось установить обновление. Попробуйте ещё раз или скачайте его с GitHub.";
    UpdateManual => "Download the new version from the release page.", "Скачайте новую версию на странице релиза.";
    UpdateToast => "A new version is available", "Доступна новая версия";
    UpdateReadyToast => "Update ready. Restart to apply.", "Обновление готово. Перезапустите, чтобы применить.";
    SourceCode => "Source code", "Исходный код";
    EqPreset => "Preset", "Пресет";
    License => "GPL-3.0 licence", "Лицензия GPL-3.0";
    WordLyrics => "Word-by-word highlight", "Подсветка по словам";
    PreferWordSynced => "Prefer word-synced lyrics", "Приоритет тексту по словам";
    PreferWordSyncedNote => "When off, sources are asked in priority order and the first result wins", "Если выключено, побеждает первый результат в порядке приоритета источников";
    FckCensor => "Uncensored originals", "Оригиналы без цензуры";
    PlayOnLaunch => "Autoplay on launch", "Автовоспроизведение";
    FadeTitle => "Fade in/out", "Плавное затухание";
    FadeNote => "Smooths play, pause and stop transitions", "Смягчает старт, паузу и остановку трека";
    FadeOff => "Off", "Выкл";
    FadeMs => "ms", "мс";
    FckCensorNote => "Replaces censored tracks with originals when available", "Подставляет оригиналы вместо цензурных версий";
    FkCensorNoCredits => "This track comes from FckCensor, so Yandex Music has no credits for it. Only the artist, album and length are shown.", "Этот трек загружен из FckCensor, поэтому в Яндекс Музыке нет его карточки. Показаны только исполнитель, альбом и длительность.";
    SetHistory => "History", "История";
    SearchHistory => "Search history", "История поиска";
    ClearShort => "Clear", "Очистить";
    ClearQueue => "Clear", "Очистить";
    HistoryEmpty => "Empty", "Пусто";
    HistoryCleared => "History cleared", "История очищена";
    IdHidden => "Hover to reveal login", "Наведите, чтобы увидеть логин";
    SetSound => "Playback", "Воспроизведение";
    SetPlayerScreen => "Full screen", "Экран плеера";
    LyricsFont => "Font", "Шрифт";
    LyricsSources => "Lyrics priority", "Приоритет источников текста";
    LyricsSourcesNote => "The first source with lyrics wins", "Побеждает первый источник, где нашёлся текст";
    LyricsMoveUp => "Move up", "Поднять выше";
    LyricsMoveDown => "Move down", "Опустить ниже";
    ProviderYandex => "Yandex Music", "Яндекс Музыка";
    ProviderLrclib => "LRCLIB", "LRCLIB";
    ProviderLrcRed => "lrc.red", "lrc.red";
    ProviderSpicyLyrics => "Spicy Lyrics", "Spicy Lyrics";
    ProviderMusixmatch => "Musixmatch", "Musixmatch";
    ProviderNetEase => "NetEase Cloud Music", "NetEase Cloud Music";
    ProviderUnknown => "Unknown source", "Неизвестный источник";
    Autostart => "Open at login", "Запуск с системой";
    AutostartHidden => "Start in tray", "Запускать в трее";
    Backdrop => "Your picture", "Своя картинка";
    BdPick => "Choose", "Выбрать";
    BdChange => "Replace", "Заменить";
    BdRemove => "Remove", "Убрать";
    BdPicture => "Background image", "Фоновое изображение";
    LyricFace => "Font", "Шрифт";
    BdImages => "Images", "Изображения";
    BdFailed => "Couldn't open this image. Try another PNG or JPG file.", "Не удалось открыть картинку. Попробуйте другой файл PNG или JPG.";
    BdBlur => "Blur", "Размытие";
    BdDim => "Darkening", "Затемнение";
    BdEffect => "Effect", "Эффект";
    BdNone => "None", "Нет";
    BdDither => "Dither", "Дизеринг";
    BdGrain => "Grain", "Зерно";
    BdPixels => "Pixels", "Пиксели";
    BdHalftone => "Halftone", "Растр";
    BdLines => "Scanlines", "Строки";
    Storage => "Storage & cache", "Память и кэш";
    DeleteContent => "Clear", "Очистить";
    ContentDeleted => "Cache and downloads cleared", "Кэш и загрузки очищены";
    StorageUsed => "Used on disk", "Занято на диске";
    CacheLimit => "Audio cache limit", "Лимит кэша аудио";
    CacheLimitNote => "Downloaded offline tracks are never removed", "Скачанные для офлайна треки не удаляются";
    CacheLimitUnlimited => "Unlimited", "Без лимита";
    Version => "Version", "Версия";
    UpdateIdleNote => "Check for updates", "Проверить обновления";
    SetKeys => "Shortcuts", "Сочетания клавиш";
    ScPlay => "Play or pause", "Пауза и воспроизведение";
    ScSeekBack => "Back 5 seconds", "Назад на 5 секунд";
    ScSeekForward => "Forward 5 seconds", "Вперёд на 5 секунд";
    ScPrev => "Previous track", "Предыдущий трек";
    ScNext => "Next track", "Следующий трек";
    ScVolumeUp => "Volume up", "Громче";
    ScVolumeDown => "Volume down", "Тише";
    ScPageBack => "Previous page", "Предыдущая страница";
    ScPageForward => "Next page", "Следующая страница";
    KeyNone => "None", "Нет";
    KeyPress => "Press a key", "Нажмите клавишу";
    KeyHint => "Click a shortcut and press a new key. Backspace removes it.", "Нажмите на сочетание и выберите новую клавишу. Backspace убирает назначение.";
    KeyTaken => "That key is already used for", "Эта клавиша уже назначена на:";
    ScLike => "Like", "Нравится";
    ScMute => "Mute", "Без звука";
    ScNowPlaying => "Now playing screen", "Экран плеера";
    ScLyrics => "Track lyrics", "Текст трека";
    ScQueue => "Playback queue", "Очередь воспроизведения";
    ScShuffle => "Shuffle", "Перемешать";
    ScRepeat => "Repeat mode", "Режим повтора";
    ScDislike => "Dislike", "Не нравится";
    ScMiniPlayer => "Mini player", "Мини-плеер";
    ScGoHome => "Home", "Главная";
    ScGoAlbum => "Open track album", "Открыть альбом трека";
    ScSettings => "Settings", "Настройки";
    SleepTimer => "Sleep timer", "Таймер сна";
    SleepOff => "Off", "Выключен";
    SleepEndOfTrack => "End of track", "В конце трека";
    SleepMinShort => "min", "мин";
    SleepSet => "Sleep timer set", "Таймер сна включён";
    SleepCleared => "Sleep timer off", "Таймер сна отключён";
    SleepPaused => "Paused by sleep timer", "Пауза по таймеру сна";
    ScSearch => "Search", "Поиск";
    ScBack => "Back, or close a panel", "Назад или закрыть панель";
    Links => "Links", "Ссылки";
    ReportIssue => "Report a problem", "Сообщить о проблеме";
    Diagnostics => "Diagnostics", "Диагностика";
    DiagLogs => "Diagnostic logs", "Запись логов";
    DiagLogFiles => "Log files", "Файлы логов";
    OpenLogs => "Open folder", "Открыть папку";
    LogsCleared => "Logs cleared", "Логи очищены";
    ShowFps => "FPS and 1% low", "Счётчик FPS и 1% low";
    ViewLogs => "View", "Читать";
    HideLogs => "Hide", "Скрыть";
    CopyLogs => "Copy", "Копировать";
    ExportLogs => "Export", "Выгрузить";
    RefreshLogs => "Refresh", "Обновить";
    LogsCopied => "Logs copied", "Логи скопированы";
    LogsExported => "Logs exported", "Логи сохранены";
    LogsEmpty => "No log entries yet", "Записей в логе пока нет";
    LyricsBy => "Lyrics by lrc.red", "Текст: lrc.red";
    SearchTrack => "Search", "Поиск";
    UploadTrack => "Upload track", "Загрузить трек";
    AudioFiles => "Audio files", "Аудиофайлы";
    TrackUploaded => "Track added to the playlist", "Трек добавлен в плейлист";
    TrackUploadFailed => "Couldn't upload this audio file. Check the format and try again.", "Не удалось загрузить аудиофайл. Проверьте формат и попробуйте снова.";
    MiniPlayer => "Mini player", "Мини-плеер";
    MiniStyle => "Layout", "Вид";
    MiniCompact => "Bar", "Полоска";
    MiniStandard => "Card", "Карточка";
    MiniCover => "Cover", "Обложка";
    MiniAlwaysOnTop => "Always on top", "Поверх всех окон";
    MiniOpacity => "Opacity", "Прозрачность";
    MiniOnClose => "On window close", "При закрытии окна";
    MiniExpand => "Back to main window", "Вернуться в главное окно";
    QualitySaverDesc => "64 kbps", "64 кбит/с";
    QualityBalancedDesc => "192 kbps", "192 кбит/с";
    QualityBestDesc => "FLAC or 320 kbps", "FLAC или 320 кбит/с";
    WaveformBars => "Progress waveform", "Анимация прогресса";
    FavoriteArtists => "Favorite artists", "Любимые исполнители";
    MyPlaylists => "My playlists", "Мои плейлисты";
    PlaylistsCreated => "Created by you", "Вы собрали";
    PlaylistsLiked => "You liked", "Вам понравилось";
    FavoriteAlbums => "Favorite albums", "Любимые альбомы";
    DownloadedTracks => "Downloaded tracks", "Скачанные треки";
    MyDislikes => "My dislikes", "Мои дизлайки";
    RemoveDislike => "Remove dislike", "Убрать дизлайк";
    RemovedFromDislikes => "Back in recommendations", "Снова в рекомендациях";
    YandexMusic => "Yandex Music", "Яндекс Музыка";
    PrivatePlaylist => "Private playlist", "Приватный плейлист";
    PlaylistMadePrivate => "Playlist is now private", "Плейлист стал приватным";
    PlaylistMadePublic => "Playlist is now public", "Плейлист стал публичным";
    TrayHide => "Minimize", "Свернуть";
    TrayCheckUpdates => "Check for updates", "Проверить обновления";
    TrayPlayTrack => "Play", "Воспроизведение";
    TrayPrevTrack => "Previous song", "Предыдущая песня";
    TrayNextTrack => "Next song", "Следующая песня";
    TrayQuitApp => "Close app", "Закрыть приложение";
    NormalizeVolume => "Loudness normalization", "Выравнивание громкости";
    NormalizeVolumeNote => "Keeps tracks at the same volume (EBU R128)", "Держит треки на одной громкости (EBU R128)";
    Crossfade => "Crossfade", "Кроссфейд";
    CrossfadeOff => "Off", "Выкл";
    OutputDevice => "Output device", "Устройство вывода";
    SystemDefault => "System default", "По умолчанию";
    CacheFolder => "Cache & downloads folder", "Папка кэша и загрузок";
    DefaultFolder => "Default folder", "По умолчанию";
    ChooseFolder => "Choose", "Выбрать";
    ResetFolder => "Reset", "Сбросить";
    CacheFolderUpdated => "Storage folder updated", "Папка хранения обновлена";
    OfflineMode => "Offline mode", "Офлайн-режим";
    OfflineModeNote => "Play only downloaded tracks, no network calls", "Только скачанные треки, без выхода в сеть";
    OfflineOnlyTrack => "Unavailable in offline mode", "Недоступно в офлайн-режиме";
    SetIntegrations => "Integrations", "Интеграции";
    DiscordRpc => "Discord Rich Presence", "Статус в Discord";
    DiscordRpcNote => "Show what's playing in your Discord profile", "Показывать играющий трек в профиле Discord";
    LyricCopied => "Quote copied", "Цитата скопирована";
    Undo => "Undo", "Отменить";
    WinterFx => "Winter frost & snow", "Зимний иней и снег";
    WinterFxHint => "Ice frost on glass and snowfall", "Иней на стекле и снегопад";
    NewYearPreview => "Card", "Открытка";
    NewYearTitle => "Happy New Year", "С Новым годом";
    NewYearBody => "Take care of yourself and your loved ones. Wishing you a warm year with good music. If Glint makes your days better, share it with friends :)", "Берегите себя и своих близких. Пусть в новом году будет больше тепла и хорошей музыки. Если Glint радует каждый день, расскажите о нём друзьям :)";
    NewYearCheers => "Into the New Year →", "В новый год →";
    NewYearCheersUpcoming => "Into the holidays →", "К празднику →";
    ExpandPlayer => "Expand to full screen", "Развернуть на весь экран";
    CollapsePlayer => "Collapse player", "Свернуть плеер";
    ReturnToWave => "Back to My Wave", "Вернуться к Моей волне";
    OpenMiniPlayer => "Open mini player", "Открыть мини-плеер";
    CloseMiniPlayer => "Close mini player", "Закрыть мини-плеер";
    ProfileMenu => "Profile menu", "Меню профиля";
    SignOutAccount => "Sign out", "Выйти из аккаунта";
    SetScreen => "Screen", "Экран";
    SetAudio => "Audio", "Аудио";
    SetBehavior => "Behavior", "Поведение";
    SetSystemAndSync => "System & integrations", "Система и интеграции";
    HolidayMode => "Holiday theme", "Новогоднее оформление";
    HolidayModeHint => "Snow, frosted glass and holiday splash until Jan 10", "Снег, иней на стекле и праздничный запуск до 10 января";
    SnowStyleLabel => "Snowfall style", "Стиль снега";
    SnowFlakes => "Snowflakes", "Снежинки";
    SnowMixed => "Mixed", "Смешанный";
    SnowDots => "Snow", "Снег";
    ClearSnow => "Brush snow", "Смахнуть снег";
    DevAddSnow => "+5 min snow", "+5 мин снега";
    SnowDensityLabel => "Intensity", "Интенсивность";
    SnowLight => "Light", "Легко";
    SnowNormal => "Normal", "Обычно";
    SnowHeavy => "Blizzard", "Метель";
    SantaTitle => "Letter to Santa", "Письмо Деду Морозу";
    SantaPlaceholder => "Wishes for Glint", "Пожелания по развитию Glint";
    SantaSend => "Send", "Отправить";
    SantaSending => "Sending…", "Отправляем…";
    SantaSent => "Letter sent. I'll read every wish.", "Письмо улетело. Всё прочитаю и учту.";
    SantaFailed => "Couldn't send. Check your connection and try again.", "Не удалось отправить. Проверь сеть и попробуй ещё раз.";
    SetDev => "Dev tools", "Тестирование";
    DevSeasonal => "Seasonal screens & effects", "Сезонные экраны и эффекты";
    DevForceHoliday => "Force holiday season", "Принудительный новогодний сезон";
    DevForceHolidayNote => "Treat any date as Dec 15 – Jan 10 for splash and seasonal checks", "Считать любую дату праздничной (как с 15 дек по 10 янв)";
    DevNewYearCard => "New Year greeting", "Новогодняя открытка";
    DevNewYearReset => "Reset greeting & Santa letter", "Сбросить открытку и письмо";
    DevSplash => "Launch splash screen", "Экран запуска (Splash)";
    DevSplashHoliday => "Holiday", "Праздничный";
    DevSplashNormal => "Standard", "Обычный";
    DevToasts => "Toasts & UI states", "Уведомления и состояния";
    DevToastDislike => "Dislike + Undo", "Дизлайк + Отмена";
    DevToastInfo => "Info", "Инфо";
    DevToastError => "Error", "Ошибка";
    DevUpdateMock => "Simulate available update", "Симуляция обновления";
    DevUpdateMockNote => "Shows a mock update banner in Settings without downloading", "Показывает тестовое уведомление об обновлении";
    DevResetDone => "Seasonal flags reset", "Сезонные флаги сброшены";
}
