//! The interface's words in English and Russian.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Russian,
}

impl Language {
    pub fn other(self) -> Language {
        match self {
            Language::English => Language::Russian,
            Language::Russian => Language::English,
        }
    }
}

macro_rules! strings {
    ($($id:ident: $english:literal, $russian:literal;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub enum Str {
            $($id),*
        }

        const TABLE: &[(&str, &str)] = &[$(($english, $russian)),*];
    };
}

strings! {
    Title: "3D Billiards", "Бильярд 3D";
    Game: "Game", "Игра";
    GameEight: "Eight-ball", "Восьмёрка";
    GameNine: "Nine-ball", "Девятка";
    GameAmericanka: "Free pyramid", "Американка";
    Mode: "Mode", "Режим";
    ModeComputer: "Vs computer", "С компьютером";
    ModeTwoPlayers: "Two players", "Два игрока";
    ModePractice: "Practice", "Тренировка";
    ModeDemo: "Demo game", "Демонстрация";
    Level: "Level", "Уровень";
    Level1: "Novice", "Новичок";
    Level2: "Beginner", "Начинающий";
    Level3: "Amateur", "Любитель";
    Level4: "Strong", "Сильный";
    Level5: "Master", "Мастер";
    Aim: "Aim lines", "Прицел";
    AimFull: "Full", "Полный";
    AimShort: "Short", "Короткий";
    AimOff: "Off", "Нет";
    Theme: "Theme", "Тема";
    Sound: "Sound", "Звук";
    LanguageName: "English", "Русский";
    Camera: "View", "Вид";
    CameraOverview: "Overview", "Обзор";
    CameraBehind: "Behind the ball", "За шаром";
    CameraTop: "From above", "Сверху";
    NewGame: "New game", "Новая партия";
    UndoShot: "Undo shot", "Отменить удар";
    NameYou: "You", "Вы";
    NameComputer: "Computer", "Компьютер";
    NamePlayer: "Player {}", "Игрок {}";
    NameComputerN: "Computer {}", "Компьютер {}";
    ShotYou: "Your shot", "Ваш удар";
    ShotComputer: "Computer's shot", "Удар компьютера";
    ShotPlayer: "Player {} to shoot", "Удар игрока {}";
    ShotComputerN: "Computer {} to shoot", "Удар компьютера {}";
    Practice: "Practice", "Тренировка";
    WinYou: "You win!", "Вы победили!";
    WinComputer: "The computer wins", "Победил компьютер";
    WinPlayer: "Player {} wins!", "Победил игрок {}!";
    WinComputerN: "Computer {} wins", "Победил компьютер {}";
    TableCleared: "Table cleared!", "Стол чист!";
    BreakYou: "You break", "Вы разбиваете";
    BreakComputer: "The computer breaks", "Разбивает компьютер";
    BreakPlayer: "Player {} breaks", "Разбивает игрок {}";
    BreakComputerN: "Computer {} breaks", "Разбивает компьютер {}";
    Breaking: "Break the rack", "Разбой пирамиды";
    Thinking: "Thinking…", "Думает…";
    Aiming: "Taking aim…", "Прицеливается…";
    Rolling: "The balls are rolling", "Шары катятся";
    PressNew: "N or «New game» to play again", "N или «Новая партия» — сыграть ещё";
    BallInHand: "Ball in hand: place the cue ball", "Шар с руки: поставьте биток";
    BallInKitchen: "Ball in hand behind the line", "Шар с руки из «дома», за линией";
    OpenTable: "Open table", "Стол открыт";
    Solids: "Solids", "Сплошные";
    Stripes: "Stripes", "Полосатые";
    OnEight: "The 8 to the {}", "Восьмёрка: {}";
    HitLowest: "Hit the {} first", "Сначала — шар {}";
    AnyBall: "Any ball at any ball", "Любой шар по любому";
    Pocket0: "near left corner", "ближняя левая угловая";
    Pocket1: "near side pocket", "ближняя средняя";
    Pocket2: "near right corner", "ближняя правая угловая";
    Pocket3: "far left corner", "дальняя левая угловая";
    Pocket4: "far side pocket", "дальняя средняя";
    Pocket5: "far right corner", "дальняя правая угловая";
    CueBall: "cue ball", "биток";
    Foul: "Foul: {}", "Фол: {}";
    FoulScratch: "the cue ball went in", "биток в лузе";
    FoulMiss: "no ball was hit", "промах по шарам";
    FoulWrongBall: "the wrong ball was hit first", "первым задет не тот шар";
    FoulNoRail: "no ball reached a cushion", "ни один шар не коснулся борта";
    FoulEightEarly: "the 8 went in too early", "восьмёрка забита раньше времени";
    FoulEightWrongPocket: "the 8 went into the wrong pocket", "восьмёрка не в ту лузу";
    FoulEightOnFoul: "the 8 went in on a foul", "восьмёрка забита с фолом";
    LogPotted: "{}: potted {}", "{}: забит {}";
    LogPottedMany: "{}: potted {}", "{}: забиты {}";
    LogNothing: "{}: nothing potted", "{}: без забитых";
    LogFoul: "{}: foul, {}", "{}: фол, {}";
    LogSolids: "{}: solids", "{}: сплошные";
    LogStripes: "{}: stripes", "{}: полосатые";
    LogBack: "Back on the table: {}", "Возвращены на стол: {}";
    LogWin: "{} won the game", "{}: победа";
    Power: "Power", "Сила";
    Spin: "Spin", "Винт";
    History: "Shots", "Ход партии";
    NoShotsYet: "No shots yet", "Ударов ещё не было";
    Shots: "{} shots", "Ударов: {}";
    Left: "{} left", "Осталось: {}";
    ToWin: "of {}", "из {}";
    Footer: "F1 help · Tab panel · F11 full screen", "F1 справка · Tab панель · F11 весь экран";
    Controls: "Controls", "Управление";
    KeyMove: "Mouse", "Мышь";
    KeyShiftMove: "Shift + mouse", "Shift + мышь";
    KeyPull: "Press, pull back", "Нажать и оттянуть";
    KeyClick: "Click ball / pocket", "Щелчок: шар / луза";
    KeyDragCue: "Drag the cue ball", "Тащить биток";
    KeyRightDrag: "Right drag", "Правая кнопка";
    KeyWheel: "Wheel", "Колесо мыши";
    HelpAim: "Aim at the point", "Прицел в точку";
    HelpFineAim: "Fine aim", "Точная наводка";
    HelpStrike: "Strike: farther is harder", "Удар: дальше — сильнее";
    HelpClick: "Pick the ball or call the pocket", "Выбрать шар или лузу";
    HelpPlace: "Place a ball in hand", "Поставить шар с руки";
    HelpRotate: "Turn the view", "Повернуть вид";
    HelpZoom: "Zoom in and out", "Приблизить и отдалить";
    HelpShoot: "Strike with the power set", "Удар с заданной силой";
    HelpPower: "Power", "Сила удара";
    HelpTurn: "Turn the aim (Shift: finer)", "Поворот прицела (Shift — точнее)";
    HelpSpin: "Spin: where the cue strikes", "Винт: куда бьёт кий";
    HelpCenter: "Strike the middle", "Удар в центр";
    HelpCamera: "Next view", "Следующий вид";
    HelpGuide: "Aim lines", "Прицельные линии";
    HelpUndo: "Undo the shot", "Отменить удар";
    HelpNew: "New game", "Новая партия";
    HelpGame: "Next game", "Следующая игра";
    HelpMode: "Who plays", "Кто играет";
    HelpLevel: "Computer level", "Уровень компьютера";
    HelpTheme: "Next theme", "Следующая тема";
    HelpSound: "Sound on or off", "Звук вкл/выкл";
    HelpLanguage: "English / Russian", "Русский / английский";
    HelpPanel: "Show or hide the panel", "Показать/скрыть панель";
    HelpFullScreen: "Full screen", "Весь экран";
    HelpClose: "Close this help", "Закрыть справку";
    Rules: "Rules", "Правила";
    RulesEight: "Eight-ball. The first ball potted after the break gives the shooter a group: solids (1–7) or stripes (9–15). Hit a ball of your group first, then pot a ball or send one to a cushion. Potting your balls keeps the turn. With the group cleared, pot the 8 in the pocket called. The 8 potted early or on a foul loses. After a foul the opponent has ball in hand.",
        "Восьмёрка. Первый шар, забитый после разбоя, даёт группу: сплошные (1–7) или полосатые (9–15). Первым касайтесь шара своей группы, затем забейте шар или доведите любой до борта. Забили свой — бьёте снова. Очистив группу, забейте восьмёрку в заказанную лузу. Восьмёрка, забитая раньше или с фолом, — поражение. После фола соперник получает шар с руки.";
    RulesNine: "Nine-ball. The cue ball must first hit the lowest ball on the table. Any ball potted on a fair shot keeps the turn, and the 9 potted on a fair shot wins, even early. A shot that pots nothing must send a ball to a cushion. After a foul the opponent has ball in hand anywhere.",
        "Девятка. Биток должен первым коснуться шара с наименьшим номером. Любой шар, забитый без фола, даёт следующий удар, а девятка, забитая без фола, — победу, даже раньше времени. Если ничего не забито, какой-то шар должен коснуться борта. После фола соперник ставит биток куда угодно.";
    RulesAmericanka: "Free pyramid. Sixteen balls on a big table with tight pockets. After the break any ball may be struck at any other; every ball potted on a fair shot counts, the struck one too, and the shooter goes on. Hitting nothing, or potting nothing with no ball reaching a cushion, is a foul: one of the shooter's balls goes back on the table. Eight balls win.",
        "Американка. Шестнадцать шаров на большом столе с узкими лузами. После разбоя можно бить любым шаром по любому; каждый шар, забитый без фола, засчитывается, в том числе биток, и удар повторяется. Промах или удар без забитого шара, после которого ни один шар не коснулся борта, — фол: один из шаров нарушителя возвращается на стол. Побеждает забивший восемь.";
    NothingToUndo: "No shots to take back", "Нечего отменять";
    CallPocket: "Click a pocket to call it for the 8", "Щёлкните по лузе, чтобы заказать её";
}

impl Str {
    /// The name of a computer level from 1 to 5.
    pub fn level(level: i32) -> Str {
        [Str::Level1, Str::Level2, Str::Level3, Str::Level4, Str::Level5][(level.clamp(1, 5) - 1) as usize]
    }

    /// The name of a pocket, as the table numbers them.
    pub fn pocket(pocket: usize) -> Str {
        [Str::Pocket0, Str::Pocket1, Str::Pocket2, Str::Pocket3, Str::Pocket4, Str::Pocket5][pocket.min(5)]
    }
}

pub fn tr(id: Str, language: Language) -> &'static str {
    let (english, russian) = TABLE[id as usize];
    match language {
        Language::English => english,
        Language::Russian => russian,
    }
}

/// A text with each "{}" in it replaced by the next of the values.
pub fn fill(text: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut parts = text.split("{}");
    let mut filled = parts.next().unwrap_or_default().to_owned();
    for (part, value) in parts.zip(values) {
        filled += &value.to_string();
        filled += part;
    }
    filled
}
