//! Interface language: detection, a fallback-to-English catalog, plurals and dates.

use std::fmt::Display;
use std::sync::OnceLock;

mod errors;
pub use errors::{localized_error, localized_error_in};

/// The interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    /// English, the source language of every string.
    En,
    /// Brazilian Portuguese.
    PtBr,
}

static LANG: OnceLock<Lang> = OnceLock::new();

/// Maps a BCP-47 tag to a language: "pt" or "pt-*" (any case) selects `PtBr`, anything else `En`.
pub(crate) fn lang_for(tag: Option<&str>) -> Lang {
    let Some(tag) = tag else { return Lang::En };
    let primary = tag.split(['-', '_']).next().unwrap_or_default();
    if primary.eq_ignore_ascii_case("pt") {
        Lang::PtBr
    } else {
        Lang::En
    }
}

/// Sets the process language once; later calls are ignored.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the launch path hands over an owned tag"
)]
pub fn init(tag: Option<String>) {
    let _ = LANG.set(lang_for(tag.as_deref()));
}

/// The process language (`En` until `init`).
pub fn lang() -> Lang {
    LANG.get().copied().unwrap_or(Lang::En)
}

/// Formats a civil date using macOS regional settings.
pub fn numeric_date(date: jiff::civil::Date) -> String {
    tally_platform::locale::format_date(date)
}

/// Parses natural-language and ISO dates as well as the macOS short-date format.
pub fn parse_date(input: &str, today: jiff::civil::Date) -> Option<jiff::civil::Date> {
    tally_core::parse_date_input(input, today).or_else(|| tally_platform::locale::parse_date(input))
}

/// Translates a fixed English string.
pub fn t(en: &'static str) -> &'static str {
    t_in(lang(), en)
}

/// Translates `template` then fills each `{}` in order with `args`.
pub fn tf(template: &'static str, args: &[&dyn Display]) -> String {
    fill(t(template), args)
}

/// Same as `tf` but for an explicit language.
pub fn tf_in(language: Lang, template: &'static str, args: &[&dyn Display]) -> String {
    fill(t_in(language, template), args)
}

/// Formats journal feedback without changing the persisted label.
pub fn journal_notice(template: &'static str, label: &str) -> String {
    journal_notice_in(lang(), template, label)
}

fn journal_notice_in(language: Lang, template: &'static str, label: &str) -> String {
    tf_in(language, template, &[&t_in(language, label)])
}

/// Picks the singular or plural English form, translated, and fills `{}` with `count`.
pub fn tn(count: u64, one: &'static str, other: &'static str) -> String {
    tn_in(lang(), count, one, other)
}

/// Same as `t` but for an explicit language.
pub fn t_in(lang: Lang, en: &str) -> &str {
    match lang {
        Lang::En => en,
        Lang::PtBr => PT_BR
            .binary_search_by_key(&en, |&(key, _)| key)
            .ok()
            .and_then(|index| PT_BR.get(index))
            .map_or(en, |&(_, pt)| pt),
    }
}

/// Same as `tn` but for an explicit language.
///
/// Takes borrowed forms so a bridge can pass strings that arrive at runtime;
/// a form missing from the catalog falls back to the English text.
pub fn tn_in(lang: Lang, count: u64, one: &str, other: &str) -> String {
    let singular = match lang {
        Lang::En => count == 1,
        Lang::PtBr => count <= 1,
    };
    // One English form, two Portuguese ones: the catalog keeps the singular under "(singular)".
    let template = if lang == Lang::PtBr && singular && one == other {
        match one {
            "· {} snoozed" => "· {} snoozed (singular)",
            "{} late" => "{} late (singular)",
            "{} due" => "{} due (singular)",
            _ => one,
        }
    } else if singular {
        one
    } else {
        other
    };
    fill(t_in(lang, template), &[&count])
}

/// Replaces each `{}` in order with the matching argument; extra placeholders stay as written.
fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut args = args.iter();
    let mut rest = template;
    while let Some(at) = rest.find("{}") {
        out.push_str(rest.get(..at).unwrap_or_default());
        match args.next() {
            Some(arg) => out.push_str(&arg.to_string()),
            None => out.push_str("{}"),
        }
        rest = rest.get(at + 2..).unwrap_or_default();
    }
    out.push_str(rest);
    out
}

const EN_WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const PT_WEEKDAYS: [&str; 7] = [
    "segunda-feira",
    "terça-feira",
    "quarta-feira",
    "quinta-feira",
    "sexta-feira",
    "sábado",
    "domingo",
];
const EN_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const PT_MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];
const EN_MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const PT_MONTHS_SHORT: [&str; 12] = [
    "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
];

fn name(names: &'static [&'static str], index: usize) -> &'static str {
    names.get(index).copied().unwrap_or_default()
}

fn month_index(date: jiff::civil::Date) -> usize {
    usize::try_from(date.month() - 1).unwrap_or_default()
}

/// "3 Dec" / "3 dez".
pub fn short_date(lang: Lang, date: jiff::civil::Date) -> String {
    let months = match lang {
        Lang::En => &EN_MONTHS_SHORT,
        Lang::PtBr => &PT_MONTHS_SHORT,
    };
    format!("{} {}", date.day(), name(months, month_index(date)))
}

/// "Tuesday, 3 December" / "terça-feira, 3 de dezembro".
pub fn long_date(lang: Lang, date: jiff::civil::Date) -> String {
    let weekday = usize::try_from(date.weekday().to_monday_zero_offset()).unwrap_or_default();
    let (weekdays, months, joiner) = match lang {
        Lang::En => (&EN_WEEKDAYS, &EN_MONTHS, " "),
        Lang::PtBr => (&PT_WEEKDAYS, &PT_MONTHS, " de "),
    };
    format!(
        "{}, {}{joiner}{}",
        name(weekdays, weekday),
        date.day(),
        name(months, month_index(date))
    )
}

/// Relative day wording without a prefix: "yesterday", "today", "tomorrow",
/// a weekday 2 to 6 days ahead, otherwise `short_date`.
pub fn relative_date(lang: Lang, date: jiff::civil::Date, today: jiff::civil::Date) -> String {
    let days = (date - today).get_days();
    match days {
        -1 => t_in(lang, "yesterday").to_owned(),
        0 => t_in(lang, "today").to_owned(),
        1 => t_in(lang, "tomorrow").to_owned(),
        2..=6 => weekday_short(lang, date.weekday()).to_owned(),
        _ => short_date(lang, date),
    }
}

/// A day as a sentence ending: "yesterday" / "today" / "tomorrow", a weekday
/// 2 to 6 days ahead as "on Fri" ("na sex", "no sáb"), otherwise "on 12 Dec"
/// ("em 12 dez").
pub fn day_phrase(lang: Lang, date: jiff::civil::Date, today: jiff::civil::Date) -> String {
    use jiff::civil::Weekday;
    match (date - today).get_days() {
        -1..=1 => relative_date(lang, date, today),
        2..=6 => match date.weekday() {
            Weekday::Monday => t_in(lang, "on Mon"),
            Weekday::Tuesday => t_in(lang, "on Tue"),
            Weekday::Wednesday => t_in(lang, "on Wed"),
            Weekday::Thursday => t_in(lang, "on Thu"),
            Weekday::Friday => t_in(lang, "on Fri"),
            Weekday::Saturday => t_in(lang, "on Sat"),
            Weekday::Sunday => t_in(lang, "on Sun"),
        }
        .to_owned(),
        _ => tf_in(lang, "on {}", &[&short_date(lang, date)]),
    }
}

/// "due yesterday" / "due Fri" / "due 12 Dec": the row's due label.
pub fn due_label(lang: Lang, date: jiff::civil::Date, today: jiff::civil::Date) -> String {
    tf_in(lang, "due {}", &[&relative_date(lang, date, today)])
}

/// "hard due yesterday" / "hard due Fri": a hard deadline's label.
pub fn hard_due_label(lang: Lang, date: jiff::civil::Date, today: jiff::civil::Date) -> String {
    tf_in(lang, "hard due {}", &[&relative_date(lang, date, today)])
}

/// The List's Due column: "Today" / "Tomorrow" / "Fri" / "20 Nov", and for a past date the
/// calmer "From yesterday" / "From Tue" / "From 20 Nov" (Swift draws a clock icon before it).
pub fn list_due_label(lang: Lang, date: jiff::civil::Date, today: jiff::civil::Date) -> String {
    let days = (date - today).get_days();
    match days {
        ..=-1 => tf_in(lang, "From {}", &[&since_date(lang, date, today)]),
        0 => t_in(lang, "Today").to_owned(),
        1 => t_in(lang, "Tomorrow").to_owned(),
        _ => capitalize_first(lang, relative_date(lang, date, today)),
    }
}

/// Upper-cases the first letter of a Portuguese weekday so it sits beside "Hoje" and "Amanhã"
/// in the Due column; English and digit-led dates ("14 dez") pass through unchanged.
fn capitalize_first(lang: Lang, text: String) -> String {
    let mut chars = text.chars();
    match (lang, chars.next()) {
        (Lang::PtBr, Some(first)) => first.to_uppercase().chain(chars).collect(),
        _ => text,
    }
}

/// A past date as "yesterday", a weekday (2 to 6 days back) or `short_date`.
fn since_date(lang: Lang, date: jiff::civil::Date, today: jiff::civil::Date) -> String {
    match (date - today).get_days() {
        -1 => t_in(lang, "yesterday").to_owned(),
        -6..=-2 => weekday_short(lang, date.weekday()).to_owned(),
        _ => short_date(lang, date),
    }
}

/// The one-letter glyph for a block kind: D, R, A in English; F, R, A in Portuguese
/// (Foco profundo, Reativo, Administrativo). Letters stand in for colour so the kind never
/// rides on colour alone.
pub const fn block_initial(lang: Lang, kind: tally_core::BlockKind) -> &'static str {
    use tally_core::BlockKind;
    match (lang, kind) {
        (Lang::En, BlockKind::Deep) => "D",
        (Lang::PtBr, BlockKind::Deep) => "F",
        (_, BlockKind::Reactive) => "R",
        (_, BlockKind::Admin) => "A",
    }
}

/// A repeat rule's short label in `lang`.
///
/// "every 3 days" / "every Mon Thu" / "every 2 weeks on Fri" / "monthly on the 1st", or
/// "a cada 3 dias" / "toda semana: seg e qui" / "a cada 2 semanas: sex" / "todo mês no dia 1".
pub fn rule_label(lang: Lang, rule: tally_core::Recurrence) -> String {
    use tally_core::Recurrence;
    if lang == Lang::En {
        return rule.english_label();
    }
    match rule {
        Recurrence::EveryDays(1) => t_in(lang, "every day").to_owned(),
        Recurrence::EveryDays(days) => tf_in(lang, "every {} days", &[&days]),
        Recurrence::EveryWeeks { interval: 1, days } => {
            tf_in(lang, "every {}", &[&weekday_list(lang, days)])
        }
        Recurrence::EveryWeeks { interval, days } => tf_in(
            lang,
            "every {} weeks on {}",
            &[&interval, &weekday_list(lang, days)],
        ),
        Recurrence::Monthly { day } => tf_in(lang, "monthly on the {}", &[&day]),
    }
}

/// Short weekday names, Monday first: "Mon Thu" in English, "seg, qua e sex" in Portuguese.
fn weekday_list(lang: Lang, days: tally_core::WeekdaySet) -> String {
    let names: Vec<&str> = days.iter().map(|day| weekday_short(lang, day)).collect();
    match (lang, names.split_last()) {
        (Lang::PtBr, Some((last, rest))) if !rest.is_empty() => {
            format!("{} e {last}", rest.join(", "))
        }
        _ => names.join(" "),
    }
}

/// A preferred block as its start time and kind: "15:00 Admin" / "15:00 Administrativo".
pub fn pref_block_label(lang: Lang, pref: tally_core::PreferredBlock) -> String {
    use tally_core::BlockKind;
    let kind = match pref.kind {
        BlockKind::Deep => t_in(lang, "Deep"),
        BlockKind::Reactive => t_in(lang, "Reactive"),
        BlockKind::Admin => t_in(lang, "Admin"),
    };
    format!(
        "{:02}:{:02} {kind}",
        pref.start_min / 60,
        pref.start_min % 60
    )
}

/// "chase today" / "chase tomorrow" / "chase Fri" / "chase 12 Dec" / "to chase since Tue":
/// the Waiting and Triage chase label.
pub fn chase_label(lang: Lang, date: jiff::civil::Date, today: jiff::civil::Date) -> String {
    let days = (date - today).get_days();
    match days {
        ..=-1 => tf_in(lang, "to chase since {}", &[&since_date(lang, date, today)]),
        0 => t_in(lang, "chase today").to_owned(),
        1 => t_in(lang, "chase tomorrow").to_owned(),
        _ => tf_in(lang, "chase {}", &[&relative_date(lang, date, today)]),
    }
}

/// "1 day" / "10 days": how long a task has waited.
pub fn waited_label(lang: Lang, days: u32) -> String {
    tn_in(lang, u64::from(days), "waiting {} day", "waiting {} days")
}

/// "Friday" / "sexta-feira".
pub fn weekday_long(lang: Lang, weekday: jiff::civil::Weekday) -> &'static str {
    let names = match lang {
        Lang::En => &EN_WEEKDAYS,
        Lang::PtBr => &PT_WEEKDAYS,
    };
    let index = usize::try_from(weekday.to_monday_zero_offset()).unwrap_or_default();
    name(names, index)
}

const EN_WEEKDAYS_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const PT_WEEKDAYS_SHORT: [&str; 7] = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];

/// "Mon" / "seg".
pub fn weekday_short(lang: Lang, weekday: jiff::civil::Weekday) -> &'static str {
    let names = match lang {
        Lang::En => &EN_WEEKDAYS_SHORT,
        Lang::PtBr => &PT_WEEKDAYS_SHORT,
    };
    let index = usize::try_from(weekday.to_monday_zero_offset()).unwrap_or_default();
    name(names, index)
}

/// "5 h" / "2.5 h" / "2,5 h": minutes as hours, one decimal at most.
pub fn hours_label(lang: Lang, minutes: u32) -> String {
    // Tenths of an hour, rounded half up.
    let tenths = (minutes * 10 + 30) / 60;
    let (whole, tenth) = (tenths / 10, tenths % 10);
    let separator = match lang {
        Lang::En => '.',
        Lang::PtBr => ',',
    };
    if tenth == 0 {
        format!("{whole} h")
    } else {
        format!("{whole}{separator}{tenth} h")
    }
}

/// "Week: 5 h committed · 2.5 h flexible": the week strip's totals, this
/// week's block hours only.
pub fn week_totals_label(lang: Lang, committed_min: u32, flexible_min: u32) -> String {
    tf_in(
        lang,
        "Week: {} committed · {} flexible",
        &[
            &hours_label(lang, committed_min),
            &hours_label(lang, flexible_min),
        ],
    )
}

/// The pt-BR table: (English, Portuguese) pairs.
///
/// Keep it sorted by English key in plain byte order of `&str` (so `{` sorts after letters),
/// with no duplicate keys: `t_in` binary-searches it and a test enforces this.
pub(crate) static PT_BR: &[(&str, &str)] = &[
    (
        " (skipped dates already passed)",
        " (datas já passadas foram puladas)",
    ),
    (" · chase today", " · cobrar hoje"),
    (" · to chase", " · a cobrar"),
    (
        "\"{}\" is not a valid colour. Use a #RRGGBB value such as #3366CC.",
        "\"{}\" não é uma cor válida. Use um valor #RRGGBB, como #3366CC.",
    ),
    (
        "\"{}\" is not a valid icon. Use the form tabler:<slug>, for example tabler:star.",
        "\"{}\" não é um ícone válido. Use o formato tabler:<slug>, por exemplo tabler:star.",
    ),
    ("+ Folder", "+ Pasta"),
    ("+ Project", "+ Projeto"),
    ("1–4 priority", "1–4 prioridade"),
    ("5 Dec", "5 dez"),
    ("? keys", "? teclas"),
    (
        "A WIP cap of {} is out of range. Choose a number from 1 to 32.",
        "Um limite de WIP de {} está fora do intervalo. Escolha um número de 1 a 32.",
    ),
    (
        "A backup was asked to overwrite the live database or one of its files.",
        "Um backup foi solicitado para sobrescrever o banco de dados em uso ou um dos arquivos dele.",
    ),
    (
        "A block must start before it ends and finish by midnight. Adjust its times.",
        "Um bloco deve começar antes de terminar e acabar até a meia-noite. Ajuste os horários.",
    ),
    (
        "A database key exists, but the database file is missing.",
        "Existe uma chave de banco de dados, mas o arquivo do banco não foi encontrado.",
    ),
    (
        "A repeating task needs a due date. Clear Repeat first.",
        "Uma tarefa recorrente precisa de data. Limpe Repetir primeiro.",
    ),
    (
        "A section needs a project. Pick a project first.",
        "Uma seção precisa de um projeto. Escolha um projeto primeiro.",
    ),
    (
        "A started task cannot be snoozed. Complete or drop it first.",
        "Uma tarefa iniciada não pode ser adiada. Conclua ou descarte primeiro.",
    ),
    (
        "A task row contains a value this version cannot read ({}).",
        "Uma linha de tarefa contém um valor que esta versão não consegue ler ({}).",
    ),
    (
        "A {} with that name already exists. Pick another name.",
        "Já existe {} com esse nome. Escolha outro nome.",
    ),
    ("Accept all", "Aceitar tudo"),
    ("Accept all proposals", "Aceitar todas as propostas"),
    (
        "Accept proposals in this block",
        "Aceitar as propostas deste bloco",
    ),
    ("Accepted {} task · ⌘Z", "{} tarefa aceita · ⌘Z"),
    ("Accepted {} tasks · ⌘Z", "{} tarefas aceitas · ⌘Z"),
    ("Active", "Ativa"),
    ("Add a block", "Adicionar um bloco"),
    (
        "Add a block after the selected one",
        "Adicionar um bloco depois do selecionado",
    ),
    (
        "Add a block to this day before saving it as a template.",
        "Adicione um bloco a este dia antes de salvá-lo como modelo.",
    ),
    (
        "Add a name, then try again.",
        "Adicione um nome e tente de novo.",
    ),
    (
        "Add a title, then try again.",
        "Adicione um título e tente de novo.",
    ),
    ("Add block", "Adicionar bloco"),
    ("Add block after this one", "Adicionar bloco depois deste"),
    ("Add notes…", "Adicionar notas…"),
    ("Add section", "Adicionar seção"),
    ("Add section…", "Adicionar seção…"),
    ("Added to Inbox", "Adicionada à Entrada"),
    ("Admin", "Administrativo"),
    ("Admin work", "Trabalho administrativo"),
    ("All", "Todas"),
    ("All day", "Dia todo"),
    ("All tasks", "Todas as tarefas"),
    ("Allow calendar access…", "Permitir acesso ao calendário…"),
    ("Also planned", "Também planejado"),
    ("Animals", "Animais"),
    (
        "Another person is named {}. Rename them, then undo again.",
        "Outra pessoa se chama {}. Renomeie-a e desfaça de novo.",
    ),
    (
        "Another project is named {}. Rename it, then undo again.",
        "Outro projeto se chama {}. Renomeie-o e desfaça de novo.",
    ),
    (
        "Another section in this project is named {}. Rename it, then undo again.",
        "Outra seção deste projeto se chama {}. Renomeie-a e desfaça de novo.",
    ),
    ("Appearance", "Aparência"),
    ("Apply", "Aplicar"),
    ("Archive", "Arquivar"),
    ("Archive {}?", "Arquivar {}?"),
    ("Archive…", "Arquivar…"),
    ("Arrows", "Setas"),
    (
        "At the limit: finish or drop one first.",
        "No limite: conclua ou descarte uma antes.",
    ),
    ("Back Up Vault", "Fazer backup do cofre"),
    ("Back to projects", "Voltar aos projetos"),
    ("Backed up to {}", "Backup salvo em {}"),
    ("Badges", "Distintivos"),
    ("Block", "Bloco"),
    ("Block: {}", "Bloco: {}"),
    (
        "Blocks on the same day cannot overlap. Move or shorten one.",
        "Blocos no mesmo dia não podem se sobrepor. Mova ou encurte um.",
    ),
    ("Brand", "Marcas"),
    ("Buildings", "Edifícios"),
    ("CAPTURE", "CAPTURAR"),
    ("Calendar", "Calendário"),
    (
        "Calendar access is off. Turn it on in System Settings › Privacy & Security › Calendars.",
        "O acesso ao calendário está desativado. Ative em Ajustes do Sistema › Privacidade e Segurança › Calendários.",
    ),
    ("Cancel", "Cancelar"),
    (
        "Cannot {} a task in the {} state. Choose another task or action.",
        "Não é possível {} uma tarefa no estado {}. Escolha outra tarefa ou ação.",
    ),
    (
        "Captured tasks wait here until you triage them.",
        "As tarefas capturadas esperam aqui até você fazer a triagem.",
    ),
    ("Capture…", "Capturar…"),
    ("Change icon…", "Alterar ícone…"),
    ("Changes discarded", "Alterações descartadas"),
    ("Charts", "Gráficos"),
    ("Chase in 1 week", "Cobrar em 1 semana"),
    ("Chase in 2 working days", "Cobrar em 2 dias úteis"),
    ("Chase {}", "Cobrar {}"),
    (
        "Check that your home folder is writable and has room for the database.",
        "Verifique se a sua pasta pessoal permite gravação e tem espaço para o banco de dados.",
    ),
    (
        "Check that ~/Library/Application Support/Tally is readable and writable, then relaunch Tally.",
        "Verifique se ~/Library/Application Support/Tally pode ser lida e gravada e abra o Tally de novo.",
    ),
    (
        "Choose a Not planned task, then ↵ to put it in the first block it fits.",
        "Escolha uma tarefa não planejada e use ↵ para colocá-la no primeiro bloco em que couber.",
    ),
    (
        "Choose a different backup folder and try again.",
        "Escolha outra pasta de backup e tente de novo.",
    ),
    (
        "Choose a different name and try again.",
        "Escolha outro nome e tente de novo.",
    ),
    (
        "Choose a project for the section.",
        "Escolha um projeto para a seção.",
    ),
    (
        "Choose a project to focus on",
        "Escolha um projeto para focar",
    ),
    ("Choose an icon", "Escolher um ícone"),
    (
        "Click an action to run it · ? or esc to close",
        "Clique numa ação para executá-la · ? ou esc para fechar",
    ),
    ("Close", "Fechar"),
    ("Colour", "Cor"),
    ("Committed", "Comprometido"),
    (
        "Committed time: the filled part of the bar.",
        "Tempo comprometido: a parte preenchida da barra.",
    ),
    ("Communication", "Comunicação"),
    ("Complete", "Concluir"),
    (
        "Completed “{}” · next on {}",
        "Concluída “{}” · próxima em {}",
    ),
    ("Computers", "Computadores"),
    ("Confirm swap", "Confirmar troca"),
    (
        "Could not accept the block.",
        "Não foi possível aceitar o bloco..",
    ),
    (
        "Could not accept the plan.",
        "Não foi possível aceitar o plano..",
    ),
    (
        "Could not archive the project. {}",
        "Não foi possível arquivar o projeto. {}",
    ),
    (
        "Could not assign the project. {}",
        "Não foi possível atribuir o projeto. {}",
    ),
    (
        "Could not assign the section. {}",
        "Não foi possível atribuir a seção. {}",
    ),
    (
        "Could not back up: {}. Check the folder and try again.",
        "Não foi possível fazer o backup: {}. Verifique a pasta e tente de novo.",
    ),
    (
        "Could not change the WIP cap. {}",
        "Não foi possível alterar o limite de tarefas em andamento. {}",
    ),
    (
        "Could not change the block flexibility.",
        "Não foi possível alterar a flexibilidade do bloco..",
    ),
    (
        "Could not change the block kind.",
        "Não foi possível alterar o tipo do bloco..",
    ),
    (
        "Could not change the block.",
        "Não foi possível alterar o bloco.",
    ),
    (
        "Could not change the priority. {}",
        "Não foi possível mudar a prioridade. {}",
    ),
    (
        "Could not complete the task. {}",
        "Não foi possível concluir a tarefa. {}",
    ),
    (
        "Could not create the block. {}",
        "Não foi possível criar o bloco. {}",
    ),
    (
        "Could not create the folder. {}",
        "Não foi possível criar a pasta. {}",
    ),
    (
        "Could not create the person. {}",
        "Não foi possível criar a pessoa. {}",
    ),
    (
        "Could not create the project. {}",
        "Não foi possível criar o projeto. {}",
    ),
    (
        "Could not create the section. {}",
        "Não foi possível criar a seção. {}",
    ),
    (
        "Could not create today's template blocks. {}",
        "Não foi possível criar os blocos do modelo de hoje. {}",
    ),
    (
        "Could not create {}'s template blocks. {}",
        "Não foi possível criar os blocos do modelo de {}. {}",
    ),
    ("Could not create {}. {}", "Não foi possível criar {}. {}"),
    (
        "Could not delegate the task. {}",
        "Não foi possível delegar a tarefa. {}",
    ),
    (
        "Could not delete the block.",
        "Não foi possível excluir o bloco..",
    ),
    (
        "Could not drop the task.",
        "Não foi possível descartar a tarefa..",
    ),
    (
        "Could not drop the task. {}",
        "Não foi possível descartar a tarefa. {}",
    ),
    (
        "Could not keep the task.",
        "Não foi possível manter a tarefa.",
    ),
    (
        "Could not move the block.",
        "Não foi possível mover o bloco.",
    ),
    (
        "Could not place the task.",
        "Não foi possível posicionar a tarefa.",
    ),
    (
        "Could not plan the task.",
        "Não foi possível planejar a tarefa.",
    ),
    (
        "Could not push the chase. {}",
        "Não foi possível adiar a cobrança. {}",
    ),
    ("Could not redo. {}", "Não foi possível refazer. {}"),
    (
        "Could not rename the folder. {}",
        "Não foi possível renomear a pasta. {}",
    ),
    (
        "Could not rename the person. {}",
        "Não foi possível renomear a pessoa. {}",
    ),
    (
        "Could not rename the project. {}",
        "Não foi possível renomear o projeto. {}",
    ),
    (
        "Could not rename the section. {}",
        "Não foi possível renomear a seção. {}",
    ),
    (
        "Could not resolve the held item. {}",
        "Não foi possível resolver o item urgente. {}",
    ),
    (
        "Could not restart Tally. {}",
        "Não foi possível reiniciar o Tally. {}",
    ),
    (
        "Could not resume the task. {}",
        "Não foi possível retomar a tarefa. {}",
    ),
    (
        "Could not save the change: {}. Try again.",
        "Não foi possível salvar a alteração: {}. Tente de novo.",
    ),
    (
        "Could not save the template.",
        "Não foi possível salvar o modelo.",
    ),
    (
        "Could not save the template. {}",
        "Não foi possível salvar o modelo. {}",
    ),
    (
        "Could not set the due date.",
        "Não foi possível definir a data..",
    ),
    (
        "Could not set the priority.",
        "Não foi possível definir a prioridade..",
    ),
    (
        "Could not start the task. {}",
        "Não foi possível iniciar a tarefa. {}",
    ),
    ("Could not undo. {}", "Não foi possível desfazer. {}"),
    (
        "Could not unplan the task.",
        "Não foi possível remover a tarefa do plano..",
    ),
    (
        "Could not wake the task. {}",
        "Não foi possível reativar a tarefa. {}",
    ),
    (
        "Could not work out tomorrow's snooze time. Try again, or pick a date yourself.",
        "Não foi possível calcular o horário de adiamento de amanhã. Tente de novo ou escolha uma data.",
    ),
    ("Create", "Criar"),
    (
        "Create a project first, then add sections to it to split it into parts.",
        "Crie um projeto primeiro e depois adicione seções a ele para dividi-lo em partes.",
    ),
    ("Created {}", "Criado: {}"),
    ("Currencies", "Moedas"),
    ("Current", "Atual"),
    ("Dark", "Escuro"),
    ("Database", "Banco de dados"),
    ("Day", "Dia"),
    ("Day plan · {}", "Plano do dia · {}"),
    ("Deep", "Foco profundo"),
    ("Deep work", "Trabalho profundo"),
    ("Defer", "Adiar"),
    (
        "Delegate from Triage (press d on a task), or set a task's Person in Details.",
        "Delegue pela Triagem (pressione d em uma tarefa) ou defina a Pessoa da tarefa em Detalhes.",
    ),
    ("Delegate to", "Delegar para"),
    ("Delegated · ⌘Z", "Delegada · ⌘Z"),
    ("Delegate…", "Delegar…"),
    ("Delete", "Excluir"),
    ("Delete block", "Excluir bloco"),
    ("Delete this folder?", "Excluir esta pasta?"),
    ("Delete {}?", "Excluir {}?"),
    ("Deleted {}", "Excluído: {}"),
    ("Delete…", "Excluir…"),
    ("Design", "Design gráfico"),
    ("Development", "Desenvolvimento"),
    ("Devices", "Dispositivos"),
    ("Dismiss", "Dispensar"),
    ("Document", "Documento"),
    ("Done", "Concluída"),
    ("Drop", "Descartar"),
    ("Dropped", "Descartada"),
    ("Dropped · ⌘Z", "Descartada · ⌘Z"),
    (
        "Dropped “{}” · next on {}",
        "Descartada “{}” · próxima em {}",
    ),
    ("Due", "Data"),
    ("Due date…", "Data de vencimento…"),
    (
        "Due is when you plan to work on it.",
        "O vencimento é quando você pretende trabalhar nela.",
    ),
    ("Due today", "Vence hoje"),
    ("Edit block", "Editar bloco"),
    ("Edit block…", "Editar bloco…"),
    ("End 15 min earlier", "Terminar 15 min antes"),
    ("End 15 min later", "Terminar 15 min depois"),
    (
        "Events are only shown. Tally never changes your calendar, and the planner doesn't count them.",
        "Os eventos são só exibidos. O Tally nunca altera seu calendário, e o planejador não os conta.",
    ),
    (
        "Every active task is in a block.",
        "Toda tarefa ativa está em um bloco.",
    ),
    ("Filter people…", "Filtrar pessoas…"),
    ("Filter projects…", "Filtrar projetos…"),
    ("Filter sections…", "Filtrar seções…"),
    (
        "Finish or cancel the rename to switch tabs",
        "Conclua ou cancele a renomeação para trocar de aba",
    ),
    ("Flexible", "Flexível"),
    ("Focus", "Foco"),
    ("Folders", "Pastas"),
    ("Follow System", "Seguir o sistema"),
    (
        "For every weekday (Monday to Friday)",
        "Para todos os dias úteis (segunda a sexta)",
    ),
    ("For every {}", "Para toda {}"),
    ("Frees {} min", "Libera {} min"),
    ("From {}", "Desde {}"),
    ("Full", "Cheio"),
    ("Global", "Global"),
    ("Graphite", "Grafite"),
    ("Hard due", "Vencimento fixo"),
    ("Hard due date…", "Vencimento fixo…"),
    (
        "Hard due is the date it must be finished by.",
        "O vencimento fixo é a data limite para concluir.",
    ),
    ("Held", "Urgentes"),
    (
        "Hours of this week's blocks, Monday to Sunday.",
        "Horas dos blocos desta semana, de segunda a domingo.",
    ),
    ("Icon for {}", "Ícone de {}"),
    ("Inbox", "Entrada"),
    ("Inbox empty", "Entrada vazia"),
    ("Inbox is empty", "A entrada está vazia"),
    (
        "Install a Tally build that links SQLCipher. Tally refuses to store tasks in plaintext.",
        "Instale uma versão do Tally com SQLCipher. O Tally se recusa a guardar tarefas em texto simples.",
    ),
    (
        "It has no tasks. Close this panel and press ⌘Z to undo.",
        "Ela não tem tarefas. Feche este painel e pressione ⌘Z para desfazer.",
    ),
    (
        "Its projects move to No folder.",
        "Os projetos dela passam para Sem pasta.",
    ),
    (
        "Its {} task moves to no section. Close this panel and press ⌘Z to undo.",
        "Sua {} tarefa fica sem seção. Feche este painel e pressione ⌘Z para desfazer.",
    ),
    (
        "Its {} tasks move to no section. Close this panel and press ⌘Z to undo.",
        "Suas {} tarefas ficam sem seção. Feche este painel e pressione ⌘Z para desfazer.",
    ),
    ("Jump to the running block", "Ir para o bloco em andamento"),
    ("Keep", "Manter"),
    ("Kept · ⌘Z", "Mantida · ⌘Z"),
    ("Keyboard", "Teclado"),
    ("Keyboard Shortcuts", "Atalhos de teclado"),
    ("Kind", "Tipo"),
    ("Light", "Claro"),
    ("List", "Lista"),
    ("Lower the WIP cap", "Diminuir o limite de WIP"),
    ("Manage sections", "Gerenciar seções"),
    ("Management", "Gerenciamento"),
    ("Missing task", "Tarefa não encontrada"),
    ("Move", "Mover"),
    ("Move down", "Mover para baixo"),
    (
        "Move the file aside and relaunch Tally to create a new vault.",
        "Mova o arquivo para outro lugar e abra o Tally de novo para criar um cofre novo.",
    ),
    (
        "Move the plaintext file aside and restore the encrypted vault and its matching key from a backup, or relaunch Tally to create a new vault.",
        "Mova o arquivo em texto simples para outro lugar e restaure o cofre criptografado e a chave correspondente a partir de um backup, ou abra o Tally de novo para criar um cofre novo.",
    ),
    ("Move to folder", "Mover para a pasta"),
    ("Move up", "Mover para cima"),
    ("NEXT", "A SEGUIR"),
    ("NOW", "AGORA"),
    ("New", "Novo"),
    ("New folder name", "Nome da nova pasta"),
    ("New person name", "Nome da nova pessoa"),
    ("New project in folder…", "Novo projeto na pasta…"),
    ("New project in {}", "Novo projeto em {}"),
    ("New project name", "Nome do novo projeto"),
    ("New section in {}", "Nova seção em {}"),
    ("New task…", "Nova tarefa…"),
    ("Next day", "Próximo dia"),
    ("Next month", "Próximo mês"),
    ("Next priorities", "Próximas prioridades"),
    ("Next week", "Próxima semana"),
    (
        "No active project matches.",
        "Nenhum projeto ativo corresponde.",
    ),
    ("No block", "Sem bloco"),
    (
        "No block has room for this task. Make a block longer or add one.",
        "Nenhum bloco tem espaço para esta tarefa. Alargue um bloco ou adicione outro.",
    ),
    (
        "No block today can take this task.",
        "Nenhum bloco de hoje comporta esta tarefa.",
    ),
    (
        "No blocks on this day. Try another day.",
        "Nenhum bloco neste dia. Tente outro dia.",
    ),
    ("No blocks planned", "Nenhum bloco planejado"),
    (
        "No blocks planned · ⌘2 to plan",
        "Nenhum bloco planejado · ⌘2 para planejar",
    ),
    (
        "No compatible block today or tomorrow. Left unplanned.",
        "Nenhum bloco compatível hoje ou amanhã. Ficou fora do plano.",
    ),
    ("No date", "Sem data"),
    ("No folder", "Sem pasta"),
    (
        "No folders yet. Folders group projects in the sidebar: type a name above and press return.",
        "Nenhuma pasta ainda. As pastas agrupam projetos na barra lateral: digite um nome acima e pressione return.",
    ),
    (
        "No free 60-minute slot left today.",
        "Não há horário livre de 60 minutos hoje.",
    ),
    ("No icon", "Sem ícone"),
    ("No icons match.", "Nenhum ícone encontrado."),
    (
        "No management panel is open. Open one first.",
        "Nenhum painel de gerenciamento está aberto. Abra um primeiro.",
    ),
    ("No matches.", "Nenhum resultado."),
    (
        "No one here yet. Add the people you delegate to, then press d in Triage to hand them a task.",
        "Ninguém aqui ainda. Adicione as pessoas a quem você delega e pressione d no Triage para passar uma tarefa.",
    ),
    ("No open tasks", "Nenhuma tarefa aberta"),
    (
        "No open tasks in this project",
        "Nenhuma tarefa aberta neste projeto",
    ),
    ("No planned work yet.", "Nenhum trabalho planejado ainda."),
    ("No project", "Sem projeto"),
    (
        "No project is waiting to be archived.",
        "Nenhum projeto aguarda arquivamento.",
    ),
    (
        "No projects yet. Type a name above and press return to create your first one.",
        "Nenhum projeto ainda. Digite um nome acima e pressione return para criar o primeiro.",
    ),
    ("No section", "Sem seção"),
    (
        "No sections yet. Sections split a project into parts: on the Projects tab, hover a project and choose Add section (+), or select it with ↑ ↓ and press s.",
        "Ainda não há seções. As seções dividem um projeto em partes: na aba Projetos, passe o mouse sobre um projeto e escolha Adicionar seção (+), ou selecione-o com ↑ ↓ e pressione s.",
    ),
    (
        "No swap fits today. Defer instead.",
        "Nenhuma troca cabe hoje. Adie em vez disso.",
    ),
    (
        "Not a repeat rule. Try “every 3 days”, “every mon thu”, “monthly on the 1st”.",
        "Regra inválida. Tente “a cada 3 dias”, “toda semana: seg e qui”, “todo mês no dia 1”.",
    ),
    ("Not planned", "Não planejadas"),
    (
        "Notes are too long: {} characters, limit {}. Shorten them and try again.",
        "As notas estão longas demais: {} caracteres, limite de {}. Encurte-as e tente de novo.",
    ),
    ("Nothing due today", "Nada para hoje"),
    ("Nothing else planned.", "Nada mais planejado."),
    (
        "Nothing held. Urgent arrivals wait here.",
        "Nada na faixa de urgentes. As tarefas urgentes aguardam aqui.",
    ),
    (
        "Nothing left to triage. Press return to see what's due today.",
        "Nada mais para triar. Pressione return para ver o que vence hoje.",
    ),
    ("Nothing matches", "Nada encontrado"),
    ("Nothing open", "Nada em aberto"),
    ("Nothing planned for {}.", "Nada planejado para {}."),
    (
        "Nothing planned or proposed.",
        "Nada planejado nem proposto.",
    ),
    (
        "Nothing proposed for this project today.",
        "Nada proposto para este projeto hoje.",
    ),
    ("Nothing waiting", "Nada em espera"),
    ("Nothing was planned for {}.", "Nada foi planejado para {}."),
    ("Now", "Agora"),
    ("Now, {}", "Agora, {}"),
    ("Ochre", "Ocre"),
    ("Olive", "Oliva"),
    (
        "Only active tasks that are not held can be placed. Pick another task.",
        "Só tarefas ativas e não retidas podem ser posicionadas. Escolha outra tarefa.",
    ),
    (
        "Only unplanned, unfinished tasks can be held. Pick another task.",
        "Só tarefas não planejadas e não concluídas podem ser retidas. Escolha outra tarefa.",
    ),
    ("Open System Settings", "Abrir Ajustes do Sistema"),
    ("Open details…", "Abrir detalhes…"),
    (
        "Past days are read-only. Nothing was changed.",
        "Dias passados são somente leitura. Nada foi alterado.",
    ),
    ("People", "Pessoas"),
    ("Person", "Pessoa"),
    ("Person name", "Nome da pessoa"),
    ("Person: {} · chase {}", "Pessoa: {} · cobrar em {}"),
    (
        "Pick a project first, then press return.",
        "Escolha um projeto primeiro e pressione return.",
    ),
    (
        "Place in the first block it fits",
        "Colocar no primeiro bloco em que couber",
    ),
    (
        "Placed '{}' in {}. '{}' and {} more moved to Not planned. ⌘Z undoes.",
        "'{}' posicionada em {}. '{}' e mais {} foram para Não planejadas. ⌘Z desfaz.",
    ),
    (
        "Placed '{}' in {}. '{}' moved to Not planned. ⌘Z undoes.",
        "'{}' posicionada em {}. '{}' foi para Não planejadas. ⌘Z desfaz.",
    ),
    (
        "Placed '{}' in {}. ⌘Z undoes.",
        "'{}' posicionada em {}. ⌘Z desfaz.",
    ),
    (
        "Plan every proposed task where it is proposed",
        "Planejar cada tarefa proposta onde ela foi proposta",
    ),
    ("Plan into a block", "Planejar em um bloco"),
    ("Plan into a block…", "Planejar em um bloco…"),
    ("Planned here", "Planejada aqui"),
    ("Planned now: {}", "Planejada agora: {}"),
    ("Planned · ⌘Z", "Planejada · ⌘Z"),
    ("Plum", "Ameixa"),
    (
        "Press d on a task to hand it to someone and track it here.",
        "Pressione d em uma tarefa para delegá-la a alguém e acompanhá-la aqui.",
    ),
    (
        "Press e to open Details",
        "Pressione e para abrir os Detalhes",
    ),
    (
        "Press esc for the List: started tasks have a half-filled ring.",
        "Pressione esc para a lista: tarefas iniciadas têm um anel meio preenchido.",
    ),
    (
        "Press p, or select a project in the list first.",
        "Pressione p ou selecione antes um projeto na lista.",
    ),
    (
        "Press ⌥Space anywhere, or type a task below.",
        "Pressione ⌥Space em qualquer lugar ou digite uma tarefa abaixo.",
    ),
    ("Previous day", "Dia anterior"),
    ("Previous month", "Mês anterior"),
    ("Priority", "Prioridade"),
    ("Project", "Projeto"),
    ("Project name", "Nome do projeto"),
    ("Project: {}", "Projeto: {}"),
    ("Projects", "Projetos"),
    ("Project…", "Projeto…"),
    ("Quit Tally", "Encerrar o Tally"),
    (
        "Quit and relaunch Tally to open the vault for writing, then try the backup again.",
        "Feche e abra o Tally de novo para abrir o cofre para gravação e tente o backup outra vez.",
    ),
    ("Raise the WIP cap", "Aumentar o limite de WIP"),
    ("Reactive", "Reativo"),
    ("Reactive work", "Trabalho reativo"),
    ("Redid: {}", "Refeito: {}"),
    ("Redo", "Refazer"),
    (
        "Relaunch Tally to finish updating the database.",
        "Abra o Tally de novo para concluir a atualização do banco de dados.",
    ),
    (
        "Reload Tally and choose a section inside the task's project. If the problem persists, restore the database from a backup.",
        "Recarregue o Tally e escolha uma seção dentro do projeto da tarefa. Se o problema continuar, restaure o banco de dados a partir de um backup.",
    ),
    (
        "Reload Tally. If the problem persists, restore the database from a backup.",
        "Recarregue o Tally. Se o problema continuar, restaure o banco de dados a partir de um backup.",
    ),
    (
        "Removed from {}; still open under All",
        "Removida de {}; continua aberta em Todas",
    ),
    ("Rename", "Renomear"),
    ("Rename folder", "Renomear pasta"),
    ("Rename person", "Renomear pessoa"),
    ("Rename project", "Renomear projeto"),
    ("Rename section", "Renomear seção"),
    ("Rename…", "Renomear…"),
    ("Repeat", "Repetir"),
    (
        "Restore the database from a backup and relaunch Tally.",
        "Restaure o banco de dados a partir de um backup e abra o Tally de novo.",
    ),
    (
        "Restore the database from a backup. If the problem persists, report it with the column name above.",
        "Restaure o banco de dados a partir de um backup. Se o problema continuar, relate-o com o nome da coluna acima.",
    ),
    (
        "Restore the database from an earlier backup instead of continuing with a damaged vault.",
        "Restaure o banco de dados a partir de um backup anterior em vez de continuar com um cofre danificado.",
    ),
    (
        "Restore the db-key keychain item (service dev.tally) from a backup. If you restored tally.db from a backup, restore its keychain item too. Tally will not create a new database over existing data.",
        "Restaure o item db-key do chaveiro (serviço dev.tally) a partir de um backup. Se você restaurou o tally.db de um backup, restaure também o item do chaveiro. O Tally não cria um banco de dados novo sobre dados existentes.",
    ),
    (
        "Restore the matching encrypted database from a backup. If you are certain the first launch was interrupted and no tasks were ever saved, quit Tally and remove the orphaned db-key item (service dev.tally) to retry first setup. Tally will not quietly replace missing data.",
        "Restaure o banco de dados criptografado correspondente a partir de um backup. Se você tem certeza de que a primeira abertura foi interrompida e nenhuma tarefa chegou a ser salva, feche o Tally e remova o item db-key órfão (serviço dev.tally) para repetir a configuração inicial. O Tally não substitui dados ausentes em silêncio.",
    ),
    (
        "Restore the matching keychain item from a backup. If you no longer have it, the encrypted data cannot be recovered.",
        "Restaure o item correspondente do chaveiro a partir de um backup. Se você não o tem mais, os dados criptografados não podem ser recuperados.",
    ),
    ("Resume", "Retomar"),
    ("Sage", "Sálvia"),
    ("Save as template", "Salvar como modelo"),
    (
        "Saved as the template for every weekday.",
        "Salvo como modelo para todos os dias úteis.",
    ),
    (
        "Saved as the template for every {}.",
        "Salvo como modelo para toda {}.",
    ),
    ("Search icons…", "Buscar ícones…"),
    ("Search tasks…", "Buscar tarefas…"),
    ("Section", "Seção"),
    ("Section name", "Nome da seção"),
    ("Section: {}", "Seção: {}"),
    ("Sections", "Seções"),
    ("Sections ›", "Seções ›"),
    ("Section…", "Seção…"),
    ("Select a task first.", "Selecione uma tarefa primeiro."),
    (
        "Set the HOME environment variable and relaunch Tally.",
        "Defina a variável de ambiente HOME e abra o Tally de novo.",
    ),
    ("Show All Tasks", "Mostrar todas as tarefas"),
    ("Show Day", "Mostrar Dia"),
    ("Show Focus", "Mostrar Foco"),
    ("Show Inbox", "Mostrar Entrada"),
    ("Show Snoozed", "Mostrar adiadas"),
    ("Show Today", "Mostrar Hoje"),
    ("Show Triage", "Mostrar triagem"),
    ("Show Waiting", "Mostrar Aguardando"),
    ("Show all-day events", "Mostrar eventos de dia todo"),
    ("Show events I declined", "Mostrar eventos que recusei"),
    (
        "Show or hide snoozed tasks (⇧⌘S)",
        "Mostrar ou ocultar tarefas adiadas (⇧⌘S)",
    ),
    (
        "Shows or hides snoozed tasks",
        "Mostra ou oculta tarefas adiadas",
    ),
    ("Slate blue", "Azul-ardósia"),
    ("Snooze", "Adiar"),
    ("Snooze to tomorrow", "Adiar para amanhã"),
    ("Snoozed · ⌘Z", "Adiada · ⌘Z"),
    ("Sound on Complete", "Som ao concluir"),
    ("Start", "Iniciar"),
    (
        "Start and end 15 min earlier",
        "Começar e terminar 15 min antes",
    ),
    (
        "Start and end 15 min later",
        "Começar e terminar 15 min depois",
    ),
    ("Started", "Iniciada"),
    ("State", "Estado"),
    ("Status: {}", "Situação: {}"),
    ("Suggest: {}", "Sugestão: {}"),
    ("Suggested", "Sugeridos"),
    ("Suggested for {}", "Sugerida para {}"),
    ("Swap into {}", "Trocar com {}"),
    ("Swap in…", "Trocar…"),
    (
        "Switch to the running copy of Tally, or quit it with Command-Q, then choose Try Again. Do not delete the vault lock file.",
        "Mude para a cópia do Tally em execução ou feche-a com Command-Q e escolha Tentar de novo. Não apague o arquivo de bloqueio do cofre.",
    ),
    ("Take it out of its block", "Tirar do bloco"),
    (
        "Tally can show events from the calendars on this Mac next to your blocks. It only reads them.",
        "O Tally pode mostrar eventos dos calendários deste Mac ao lado dos seus blocos. Ele só os lê.",
    ),
    (
        "Tally could not create {}: {}",
        "O Tally não conseguiu criar {}: {}",
    ),
    (
        "Tally could not find your home folder",
        "O Tally não encontrou a sua pasta pessoal",
    ),
    (
        "Tally could not find your home folder.",
        "O Tally não encontrou a sua pasta pessoal.",
    ),
    (
        "Tally could not open its database: {}",
        "O Tally não conseguiu abrir o banco de dados: {}",
    ),
    (
        "Tally could not open its database: {}.",
        "O Tally não conseguiu abrir o banco de dados: {}.",
    ),
    (
        "Tally could not read its database key from the keychain: {}",
        "O Tally não conseguiu ler a chave do banco de dados no chaveiro: {}",
    ),
    (
        "Tally could not read its database: {}",
        "O Tally não conseguiu ler o banco de dados: {}",
    ),
    (
        "Tally could not read its day plan: {}.",
        "O Tally não conseguiu ler o plano do dia: {}.",
    ),
    (
        "Tally could not run a backup: {}.",
        "O Tally não conseguiu fazer o backup: {}.",
    ),
    (
        "Tally could not save a task: {}.",
        "O Tally não conseguiu salvar uma tarefa: {}.",
    ),
    (
        "Tally could not save the folder: that name is already in use.",
        "O Tally não conseguiu salvar a pasta: esse nome já está em uso.",
    ),
    (
        "Tally could not save the person: that name is already in use.",
        "O Tally não conseguiu salvar a pessoa: esse nome já está em uso.",
    ),
    (
        "Tally could not save the project: that name is already in use.",
        "O Tally não conseguiu salvar o projeto: esse nome já está em uso.",
    ),
    (
        "Tally could not save the section: that name is already in use.",
        "O Tally não conseguiu salvar a seção: esse nome já está em uso.",
    ),
    ("Tally could not start", "O Tally não conseguiu iniciar"),
    (
        "Tally couldn't read that date. Try fri, next week or dec 18.",
        "O Tally não entendeu essa data. Tente sex, próxima semana ou 18 dez.",
    ),
    (
        "Tally couldn't read those times. Try 9–11:30.",
        "O Tally não entendeu esses horários. Tente 9–11:30.",
    ),
    (
        "Tally found a file that is not a Tally vault: {}.",
        "O Tally encontrou um arquivo que não é um cofre do Tally: {}.",
    ),
    (
        "Tally found a plaintext SQLite database where its encrypted vault belongs.",
        "O Tally encontrou um banco SQLite em texto simples onde deveria estar o cofre criptografado.",
    ),
    (
        "Tally is already running for this database.",
        "O Tally já está em execução para este banco de dados.",
    ),
    ("Tally is quitting", "O Tally está encerrando"),
    (
        "Tally refused to back up the vault: {}.",
        "O Tally se recusou a fazer backup do cofre: {}.",
    ),
    (
        "Tally — startup problem",
        "Tally — problema na inicialização",
    ),
    ("Task", "Tarefa"),
    ("Task details", "Detalhes da tarefa"),
    ("Task title", "Título da tarefa"),
    ("Tasks", "Tarefas"),
    (
        "Tasks due today, and work you have started, show here.",
        "As tarefas com vencimento hoje e o trabalho que você iniciou aparecem aqui.",
    ),
    (
        "Tasks no block could take.",
        "Tarefas que nenhum bloco comportou.",
    ),
    (
        "Tasks no block on {} could take. Press p, then ↵ to place one.",
        "Tarefas que nenhum bloco de {} comportou. Use p e depois ↵ para posicionar uma.",
    ),
    (
        "Tasks you have started count against your limit.",
        "As tarefas que você iniciou contam para o seu limite.",
    ),
    (
        "Tasks you have started count against your limit. Right-click to change the limit.",
        "As tarefas que você iniciou contam para o seu limite. Clique com o botão direito para mudar o limite.",
    ),
    ("Teal", "Verde-azulado"),
    (
        "That block has no room for this task. Pick another block or make it longer.",
        "Esse bloco não tem espaço para esta tarefa. Escolha outro bloco ou aumente-o.",
    ),
    (
        "That block is committed to another kind of work.",
        "Esse bloco é reservado para outro tipo de trabalho.",
    ),
    (
        "That block is committed to another kind of work. Pick another block or make it flexible.",
        "Esse bloco está reservado para outro tipo de trabalho. Escolha outro bloco ou torne-o flexível.",
    ),
    (
        "That name is too long: {} characters, limit {}. Shorten it and try again.",
        "O nome está longo demais: {} caracteres, limite de {}. Encurte-o e tente de novo.",
    ),
    (
        "That project is archived. Restore it first.",
        "Esse projeto está arquivado. Restaure-o primeiro.",
    ),
    (
        "That section belongs to another project. Pick one from this project.",
        "Essa seção pertence a outro projeto. Escolha uma deste projeto.",
    ),
    (
        "That task is already waiting on someone. Pick another task.",
        "Essa tarefa já está aguardando alguém. Escolha outra tarefa.",
    ),
    (
        "That task is not snoozed. Pick a snoozed task.",
        "Essa tarefa não está adiada. Escolha uma tarefa adiada.",
    ),
    (
        "That task is not waiting. Pick a task that is waiting.",
        "Essa tarefa não está aguardando. Escolha uma tarefa aguardando.",
    ),
    (
        "The backup destination could not be resolved to a regular file.",
        "O destino do backup não pôde ser resolvido para um arquivo comum.",
    ),
    (
        "The chase date {} is before today. Pick today or a later date.",
        "A data de cobrança {} é anterior a hoje. Escolha hoje ou uma data posterior.",
    ),
    (
        "The database key does not unlock the task database.",
        "A chave do banco de dados não abre o banco de dados de tarefas.",
    ),
    (
        "The database was busy, so Tally did not copy it.",
        "O banco de dados estava ocupado, então o Tally não o copiou.",
    ),
    (
        "The database was written by a newer Tally (schema {}; this build supports {}).",
        "O banco de dados foi gravado por um Tally mais novo (esquema {}; esta versão aceita {}).",
    ),
    (
        "The day plan changed. Recompute the proposal.",
        "O plano do dia mudou. Recalcule a proposta.",
    ),
    (
        "The due date is after the hard due date.",
        "A data é posterior ao vencimento fixo.",
    ),
    (
        "The due date {} is after the hard due date {}. Pick an earlier due date or move the hard due date.",
        "A data {} é posterior ao vencimento fixo {}. Escolha uma data anterior ou mude o vencimento fixo.",
    ),
    (
        "The held lane is full. Clear an item first.",
        "A faixa de urgentes está cheia. Libere um item primeiro.",
    ),
    (
        "The snooze time {} has already passed. Pick a later time.",
        "O horário de adiamento {} já passou. Escolha um horário posterior.",
    ),
    (
        "The task database exists, but its key is missing from your keychain.",
        "O banco de dados de tarefas existe, mas a chave dele não está no seu chaveiro.",
    ),
    ("Then {}", "Depois {}"),
    (
        "There is no one to delegate to. Add someone in People first.",
        "Não há ninguém para delegar. Adicione alguém em Pessoas primeiro.",
    ),
    ("There is nothing to redo.", "Não há nada para refazer."),
    ("There is nothing to undo.", "Não há nada para desfazer."),
    (
        "This Tally session opened the vault read-only, so it cannot back it up.",
        "Esta sessão do Tally abriu o cofre somente para leitura, então não consegue fazer backup dele.",
    ),
    (
        "This block has planned tasks. Unplan them, then delete the block.",
        "Este bloco tem tarefas planejadas. Desplaneje-as e exclua o bloco.",
    ),
    (
        "This block is too small for the work planned in it. Unplan a task or keep the block longer.",
        "Este bloco é pequeno demais para o trabalho planejado nele. Desplaneje uma tarefa ou mantenha o bloco maior.",
    ),
    (
        "This block's kind would exclude work already planned in it. Unplan that work or keep the kind.",
        "O tipo deste bloco excluiria trabalho já planejado nele. Desplaneje esse trabalho ou mantenha o tipo.",
    ),
    (
        "This copy of Tally cannot encrypt its database.",
        "Esta cópia do Tally não consegue criptografar o banco de dados.",
    ),
    ("This project", "Este projeto"),
    ("To triage", "Para triar"),
    ("Today", "Hoje"),
    ("Today's blocks are done", "Os blocos de hoje terminaram"),
    ("Tomorrow", "Amanhã"),
    (
        "Too long: {} characters, limit {}. Shorten it and press return.",
        "Longo demais: {} caracteres, limite de {}. Encurte e pressione return.",
    ),
    ("Triage", "Triagem"),
    ("Try Again", "Tentar de novo"),
    (
        "Try Tally → Back Up Vault again.",
        "Tente Tally → Fazer backup do cofre de novo.",
    ),
    (
        "Try a date like {}, tomorrow, fri or in 3 days.",
        "Tente uma data (em inglês) como {}, tomorrow, fri ou in 3 days.",
    ),
    (
        "Try a shorter search, or clear it with esc.",
        "Tente uma busca mais curta ou limpe-a com esc.",
    ),
    (
        "Try the backup again once any reader, such as the MCP server, or writer has finished.",
        "Tente o backup de novo depois que qualquer leitor, como o servidor MCP, ou gravador terminar.",
    ),
    (
        "Type a date: fri, next week, dec 18",
        "Digite uma data: sex, próxima semana, 18 dez",
    ),
    (
        "Type a task below to add the first one.",
        "Digite uma tarefa abaixo para adicionar a primeira.",
    ),
    (
        "Type a time range: 9–11:30, 13:00 to 14:30",
        "Digite um horário: 9–11:30, 13:00 até 14:30",
    ),
    ("Undid: {}", "Desfeito: {}"),
    ("Undo", "Desfazer"),
    (
        "Unexpected change while creating a folder.",
        "Alteração inesperada ao criar uma pasta.",
    ),
    (
        "Unexpected change while creating a person.",
        "Alteração inesperada ao criar uma pessoa.",
    ),
    (
        "Unexpected change while creating a project.",
        "Alteração inesperada ao criar um projeto.",
    ),
    (
        "Unexpected change while creating a section.",
        "Alteração inesperada ao criar uma seção.",
    ),
    ("Ungrouped", "Sem pasta"),
    (
        "Unlock your login keychain, allow Tally to use the db-key item (service dev.tally), and relaunch Tally.",
        "Desbloqueie o chaveiro de login, permita que o Tally use o item db-key (serviço dev.tally) e abra o Tally de novo.",
    ),
    ("Unplan", "Desplanejar"),
    ("Unplanned · ⌘Z", "Desplanejada · ⌘Z"),
    (
        "Update Tally to a version that understands this database, or restore an older database backup. Do not let an older build write to it.",
        "Atualize o Tally para uma versão que entenda este banco de dados ou restaure um backup mais antigo do banco. Não deixe uma versão mais antiga gravar nele.",
    ),
    (
        "Use this day's blocks for days that have none yet",
        "Usar os blocos deste dia nos dias que ainda não têm nenhum",
    ),
    ("Waiting", "Aguardando"),
    (
        "Waiting tasks keep their chase date. Change the chase date instead.",
        "Tarefas aguardando mantêm a data de cobrança. Altere a data de cobrança.",
    ),
    (
        "Week: {} committed · {} flexible",
        "Semana: {} comprometidas · {} flexíveis",
    ),
    (
        "What needs doing? Try !p1 ~fri @project",
        "O que precisa ser feito? Tente !p1 ~fri @project",
    ),
    ("When", "Quando"),
    ("Where", "Onde"),
    ("Who", "Quem"),
    (
        "You already have {} started and the cap is {}. Finish or drop one first.",
        "Você já tem {} iniciadas e o limite é {}. Conclua ou descarte uma primeiro.",
    ),
    ("a accept all", "a aceitar tudo"),
    ("accept all", "aceitar tudo"),
    ("accept block", "aceitar bloco"),
    ("accept plan", "aceitar plano"),
    ("accept task", "aceitar tarefa"),
    ("add section (projects)", "adicionar seção (projetos)"),
    ("already over", "já terminou"),
    ("an open block", "um bloco livre"),
    ("archive project", "arquivar projeto"),
    ("assign project", "atribuir projeto"),
    ("assign section", "atribuir seção"),
    ("back up vault", "fazer backup do cofre"),
    ("block kind", "tipo de bloco"),
    ("by {}", "prazo {}"),
    ("capture anywhere", "capturar em qualquer lugar"),
    ("capture task", "capturar tarefa"),
    ("capture window", "janela de captura"),
    ("change icon", "alterar ícone"),
    ("change project colour", "alterar cor do projeto"),
    ("chase +2 working days", "cobrar em +2 dias úteis"),
    ("chase in 1 week", "cobrar em 1 semana"),
    ("chase today", "cobrar hoje"),
    ("chase tomorrow", "cobrar amanhã"),
    ("chase {}", "cobrar em {}"),
    ("checked", "marcada"),
    ("clear search", "limpar a busca"),
    ("close", "fechar"),
    ("commit", "confirmar"),
    ("complete task", "concluir tarefa"),
    ("continued", "continuação"),
    ("continues after", "continua depois"),
    ("create block", "criar bloco"),
    ("create folder", "criar pasta"),
    ("create person", "criar pessoa"),
    ("create project", "criar projeto"),
    ("create section", "criar seção"),
    ("d day", "d dia"),
    ("d delegate", "d delegar"),
    ("d delete", "d excluir"),
    ("day plan", "plano do dia"),
    ("defer", "adiar"),
    ("delegate", "delegar"),
    ("delegate task", "delegar tarefa"),
    ("delete block", "excluir bloco"),
    ("delete folder", "excluir pasta"),
    ("delete person", "excluir pessoa"),
    ("delete section", "excluir seção"),
    ("displaces {} min", "desloca {} min"),
    ("done", "feito"),
    ("drop", "descartar"),
    ("drop task", "descartar tarefa"),
    (
        "due / hard due date",
        "data de vencimento / vencimento fixo",
    ),
    ("due date passed", "data vencida"),
    ("due today", "vence hoje"),
    ("due {}", "vence {}"),
    ("due…", "data…"),
    ("edit block (times, kind)", "editar bloco (horário, tipo)"),
    ("edit task", "editar tarefa"),
    (
        "edit the field to keep them",
        "edite o campo para mantê-las",
    ),
    (
        "esc again discards your changes",
        "esc de novo descarta suas alterações",
    ),
    ("esc back", "esc voltar"),
    ("esc cancel", "esc cancelar"),
    ("esc clears", "esc limpa"),
    ("esc close", "esc fechar"),
    ("esc done", "esc concluir"),
    ("esc list", "esc lista"),
    ("every day", "todo dia"),
    ("every {}", "toda semana: {}"),
    ("every {} days", "a cada {} dias"),
    ("every {} weeks on {}", "a cada {} semanas: {}"),
    ("f defer", "f adiar"),
    ("f folder", "f pasta"),
    ("file project", "mover projeto para pasta"),
    ("fits without displacing", "cabe sem deslocar nada"),
    ("focused", "em foco"),
    ("folder", "pasta"),
    ("g today", "g hoje"),
    ("h held", "h urgentes"),
    ("h l week", "h l semana"),
    ("hard due date", "data de vencimento fixo"),
    ("hard due date passed", "vencimento fixo já passou"),
    ("hard due today", "vencimento fixo hoje"),
    ("hard due {}", "vencimento fixo {}"),
    ("hard due…", "vencimento fixo…"),
    ("held lane", "faixa de urgentes"),
    ("hidden", "ocultas"),
    ("hold task", "suspender tarefa"),
    ("in progress", "em andamento"),
    ("its {} block already ended", "o bloco {} já terminou"),
    ("its {} block is full {}", "o bloco {} está cheio {}"),
    (
        "its {} block {} does not take {} tasks",
        "o bloco {} {} não aceita tarefas de {}",
    ),
    ("j / k move", "j / k mover"),
    ("j k move", "j k mover"),
    ("jump to today", "ir para hoje"),
    ("keep", "manter"),
    ("list", "lista"),
    ("monthly on the {}", "todo mês no dia {}"),
    ("move", "mover"),
    ("move block", "mover bloco"),
    ("move block 15 min", "mover bloco 15 min"),
    ("move block end 15 min", "mover fim do bloco 15 min"),
    ("move folder", "mover pasta"),
    ("move section", "mover seção"),
    ("move task", "mover tarefa"),
    ("move to folder (projects)", "mover para pasta (projetos)"),
    ("n new block", "n novo bloco"),
    ("n new task", "n nova tarefa"),
    ("new block", "novo bloco"),
    ("new task", "nova tarefa"),
    ("next / previous tab", "aba seguinte / anterior"),
    ("next on {}", "próxima em {}"),
    ("next task", "próxima tarefa"),
    ("no block with id {}", "nenhum bloco com o id {}"),
    ("no chase date", "sem data de cobrança"),
    ("no date", "sem data"),
    ("no fit", "sem encaixe"),
    ("no folder with id {}", "nenhuma pasta com o id {}"),
    ("no held item with id {}", "nenhum item retido com o id {}"),
    ("no person with id {}", "nenhuma pessoa com o id {}"),
    ("no project with id {}", "nenhum projeto com o id {}"),
    ("no section with id {}", "nenhuma seção com o id {}"),
    ("no swap fits — defer", "nenhuma troca cabe — adie"),
    ("no task with id {}", "nenhuma tarefa com o id {}"),
    ("no {} block {}", "sem bloco {} {}"),
    ("none", "nenhuma"),
    (
        "not planned lane (↵ place)",
        "lista não planejadas (↵ posicionar)",
    ),
    ("on Fri", "na sex"),
    ("on Mon", "na seg"),
    ("on Sat", "no sáb"),
    ("on Sun", "no dom"),
    ("on Thu", "na qui"),
    ("on Tue", "na ter"),
    ("on Wed", "na qua"),
    ("on {}", "em {}"),
    ("open day", "abrir dia"),
    ("open details", "abrir detalhes"),
    ("p chase later", "p cobrar depois"),
    (
        "p chases in 2 working days. ⇧p chases in 1 week.",
        "p cobra em 2 dias úteis. ⇧p cobra em 1 semana.",
    ),
    ("p place", "p posicionar"),
    ("p project", "p projeto"),
    ("person", "pessoa"),
    ("place task", "posicionar tarefa"),
    ("plan into a block", "planejar em um bloco"),
    ("planned {}", "planejada {}"),
    ("previous / next block", "bloco anterior / seguinte"),
    ("previous / next day", "dia anterior / seguinte"),
    ("previous / next week", "semana anterior / seguinte"),
    ("previous task", "tarefa anterior"),
    ("priority", "prioridade"),
    ("project", "projeto"),
    ("project focus", "foco do projeto"),
    ("project picker", "seletor de projeto"),
    ("proposed", "proposta"),
    ("proposed · ↵ accept", "proposta · ↵ aceitar"),
    ("push chase", "adiar cobrança"),
    ("r rename", "r renomear"),
    ("r resume", "r retomar"),
    ("raise / lower WIP cap", "aumentar / diminuir limite de WIP"),
    ("redo", "refazer"),
    ("reflow day", "reorganizar dia"),
    ("rename", "renomear"),
    ("rename folder", "renomear pasta"),
    ("rename person", "renomear pessoa"),
    ("rename project", "renomear projeto"),
    ("rename section", "renomear seção"),
    ("reorder (folders, sections)", "reordenar (pastas, seções)"),
    ("resolve held item", "resolver item suspenso"),
    ("resume", "retomar"),
    ("resume task", "retomar tarefa"),
    ("s add section", "s adicionar seção"),
    ("s snooze", "s adiar"),
    ("s swap", "s trocar"),
    ("s wake", "s despertar"),
    ("search", "buscar"),
    ("section", "seção"),
    ("select a row", "selecionar uma linha"),
    ("set WIP cap", "definir limite de tarefas em andamento"),
    ("set block flexibility", "definir flexibilidade do bloco"),
    ("set block kind", "definir tipo de bloco"),
    ("set due date", "definir data de vencimento"),
    ("set priority", "definir prioridade"),
    ("shown", "mostradas"),
    ("snooze", "adiar"),
    ("snooze task", "adiar tarefa"),
    ("snoozed less than a day ago", "adiada há menos de um dia"),
    ("snoozed over a day ago", "adiada há mais de um dia"),
    ("snoozed until {} {}", "adiada até {} {}"),
    ("space", "espaço"),
    ("space or ↓ choose", "espaço ou ↓ escolher"),
    ("space start", "espaço iniciar"),
    ("start", "iniciar"),
    ("start task", "iniciar tarefa"),
    ("started", "iniciada"),
    ("swap", "trocar"),
    ("tab next field", "tab próximo campo"),
    ("tab triage", "tab triagem"),
    (
        "the {} block {} is {}, not {}",
        "o bloco das {} {} é {}, não {}",
    ),
    ("this project", "este projeto"),
    ("this reference", "esta referência"),
    ("to chase since {}", "cobrar desde {}"),
    ("today", "hoje"),
    (
        "today / inbox / all tasks",
        "hoje / entrada / todas as tarefas",
    ),
    ("tomorrow", "amanhã"),
    ("triage", "triagem"),
    ("type filter", "digitar para filtrar"),
    ("type to filter", "digite para filtrar"),
    (
        "type to filter · arrows move · ← no icon · ↵ assign · esc cancel",
        "digite para filtrar · setas movem · ← sem ícone · ↵ atribuir · esc cancelar",
    ),
    ("u unplan", "u desplanejar"),
    ("unchecked", "desmarcada"),
    ("undo", "desfazer"),
    ("unplan", "desplanejar"),
    ("unplan task", "desplanejar tarefa"),
    ("waiting", "aguardando"),
    ("waiting {} day", "aguardando há {} dia"),
    ("waiting {} days", "aguardando há {} dias"),
    ("wake task", "reativar tarefa"),
    ("x dismiss", "x dispensar"),
    ("x drop", "x descartar"),
    ("yesterday", "ontem"),
    ("{} at {}", "{} às {}"),
    ("{} block", "{} bloco"),
    ("{} blocks", "{} blocos"),
    ("{} committed", "{} comprometidas"),
    ("{} day active", "ativa há {} dia"),
    ("{} day project idle", "projeto parado há {} dia"),
    ("{} day until due", "vence em {} dia"),
    ("{} day until hard due", "vencimento fixo em {} dia"),
    ("{} days active", "ativa há {} dias"),
    ("{} days project idle", "projeto parado há {} dias"),
    ("{} days until due", "vence em {} dias"),
    ("{} days until hard due", "vencimento fixo em {} dias"),
    (
        "{} delegated · {} to chase",
        "{} delegadas · {} para cobrar",
    ),
    ("{} due", "{} vencem"),
    ("{} due (singular)", "{} vence"),
    ("{} h {} min", "{} h {} min"),
    (
        "{} has 1 open task. It stays in All.",
        "{} tem 1 tarefa aberta. Ela continua em Todas.",
    ),
    (
        "{} has 1 waiting task. Reassign it first.",
        "{} tem 1 tarefa aguardando. Reatribua-a primeiro.",
    ),
    ("{} has no open tasks.", "{} não tem tarefas abertas."),
    (
        "{} has {} open tasks. They stay in All.",
        "{} tem {} tarefas abertas. Elas continuam em Todas.",
    ),
    (
        "{} has {} waiting tasks. Reassign them first.",
        "{} tem {} tarefas aguardando. Reatribua-as primeiro.",
    ),
    ("{} late", "{} atrasadas"),
    ("{} late (singular)", "{} atrasada"),
    (
        "{} leaves your people list. Close this panel and press ⌘Z to undo.",
        "{} sai da sua lista de pessoas. Feche este painel e pressione ⌘Z para desfazer.",
    ),
    ("{} min", "{} min"),
    ("{} of {}", "{} de {}"),
    ("{} of {} min planned", "{} de {} min planejados"),
    (
        "{} of {} open tasks planned today",
        "{} de {} tarefas abertas planejadas hoje",
    ),
    ("{} open", "{} abertas"),
    ("{} open task", "{} tarefa aberta"),
    ("{} open tasks", "{} tarefas abertas"),
    ("{} remaining", "{} para triar"),
    ("{} started · limit {}", "{} em andamento · limite {}"),
    ("{} started, limit {}", "{} em andamento, limite {}"),
    (
        "{} started, limit {}, {} over",
        "{} em andamento, limite {}, {} acima",
    ),
    ("{} task", "{} tarefa"),
    ("{} task due", "{} vence"),
    ("{} task remaining", "{} tarefa para triar"),
    ("{} tasks", "{} tarefas"),
    ("{} tasks due", "{} vencem"),
    ("{} tasks remaining", "{} tarefas para triar"),
    ("{} to chase", "cobrar {}"),
    ("{} waiting", "{} aguardando"),
    ("{} work only", "só trabalho {}"),
    ("{} · at {} · in {}", "{} · às {} · em {}"),
    ("{} · next", "{} · a seguir"),
    (
        "{} · next {}, then {}, {}",
        "{} · próxima em {}, depois {}, {}",
    ),
    ("{} · now", "{} · agora"),
    ("{} · until {} · {} left", "{} · até {} · faltam {}"),
    ("{} · {} planned today", "{} · {} planejadas hoje"),
    ("· {} snoozed", "· {} adiadas"),
    ("· {} snoozed (singular)", "· {} adiada"),
    ("“{}” is not a date", "“{}” não é uma data"),
    ("‹ Projects", "‹ Projetos"),
    ("← → day", "← → dia"),
    (
        "← → day · ↑ ↓ choose · ↵ plan",
        "← → dia · ↑ ↓ escolher · ↵ planejar",
    ),
    ("↑ Now", "↑ Agora"),
    ("↑ ↓ choose", "↑ ↓ escolher"),
    ("↑ ↓ rows", "↑ ↓ linhas"),
    ("→ Inbox", "→ Entrada"),
    ("↓ Now", "↓ Agora"),
    ("↵ accept block", "↵ aceitar bloco"),
    ("↵ add section", "↵ adicionar seção"),
    ("↵ add · esc cancel", "↵ adicionar · esc cancelar"),
    ("↵ create", "↵ criar"),
    ("↵ details", "↵ detalhes"),
    ("↵ done", "↵ feito"),
    ("↵ go to Today", "↵ ir para Hoje"),
    ("↵ keep", "↵ manter"),
    ("↵ move here", "↵ mover para cá"),
    (
        "↵ or esc cancels · click Archive to confirm",
        "↵ ou esc cancela · clique em Arquivar para confirmar",
    ),
    ("↵ place", "↵ posicionar"),
    ("↵ rename", "↵ renomear"),
    ("↵ select", "↵ selecionar"),
    ("⌃Tab and ⌃⇧Tab switch tabs", "⌃Tab e ⌃⇧Tab trocam de aba"),
    ("⌃Tab next tab", "⌃Tab próxima aba"),
    ("⌘/ keys", "⌘/ atalhos"),
    ("⌘K search", "⌘K buscar"),
    ("⌘Z restores it.", "⌘Z restaura."),
    ("⌘Z undo", "⌘Z desfazer"),
    ("⌥← ⌥→ week", "⌥← ⌥→ semana"),
    ("⌥↑ ⌥↓ reorder", "⌥↑ ⌥↓ reordenar"),
];

#[cfg(test)]
mod tests {
    use super::{
        Lang, PT_BR, journal_notice_in, lang_for, long_date, pref_block_label, rule_label,
        short_date, t_in, tn_in, weekday_short,
    };
    use jiff::civil::Weekday;
    use jiff::civil::date;
    use proptest::prelude::*;
    use std::collections::BTreeSet;
    use std::path::Path;
    use tally_core::{BlockKind, PreferredBlock, Recurrence, WeekdaySet};

    #[test]
    fn portuguese_tags_select_pt_br() {
        for tag in ["pt-BR", "pt", "PT-pt"] {
            assert_eq!(lang_for(Some(tag)), Lang::PtBr, "{tag}");
        }
        for tag in [Some("en-US"), Some("es"), None] {
            assert_eq!(lang_for(tag), Lang::En, "{tag:?}");
        }
    }

    #[test]
    fn untranslated_text_falls_back_to_english() {
        assert_eq!(t_in(Lang::PtBr, "zz-not-in-table"), "zz-not-in-table");
        for (key, _) in PT_BR {
            assert_eq!(t_in(Lang::En, key), *key);
        }
    }

    const JOURNAL_LABELS: &[&str] = &[
        "capture task",
        "complete task",
        "drop task",
        "snooze task",
        "wake task",
        "accept task",
        "start task",
        "assign project",
        "assign section",
        "delegate task",
        "resume task",
        "push chase",
        "set priority",
        "set due date",
        "edit task",
        "hold task",
        "resolve held item",
        "accept plan",
        "accept block",
        "unplan task",
        "place task",
        "create block",
        "move block",
        "set block kind",
        "set block flexibility",
        "delete block",
        "reflow day",
        "create folder",
        "rename folder",
        "delete folder",
        "rename project",
        "change project colour",
        "move folder",
        "file project",
        "change icon",
        "create project",
        "archive project",
        "create section",
        "create person",
        "rename person",
        "delete person",
        "rename section",
        "move section",
        "delete section",
        "set WIP cap",
    ];

    #[test]
    fn journal_labels_are_translated_without_changing_english_or_unknown_labels() {
        for &label in JOURNAL_LABELS {
            assert_ne!(
                t_in(Lang::PtBr, label),
                label,
                "missing journal label: {label}"
            );
            assert_eq!(t_in(Lang::En, label), label);
            for template in ["Undid: {}", "Redid: {}"] {
                assert!(!journal_notice_in(Lang::PtBr, template, label).contains(label));
                assert_eq!(
                    journal_notice_in(Lang::En, template, label),
                    template.replace("{}", label)
                );
            }
        }
        assert_eq!(
            t_in(Lang::PtBr, "unknown historic label"),
            "unknown historic label"
        );
        assert_eq!(
            journal_notice_in(Lang::PtBr, "Undid: {}", "unknown historic label"),
            "Desfeito: unknown historic label"
        );
    }

    #[test]
    fn snoozed_header_suffix_follows_each_language() {
        let snoozed = |language, count| tn_in(language, count, "· {} snoozed", "· {} snoozed");
        assert_eq!(snoozed(Lang::En, 1), "· 1 snoozed");
        assert_eq!(snoozed(Lang::En, 3), "· 3 snoozed");
        assert_eq!(t_in(Lang::PtBr, "· {} snoozed (singular)"), "· {} adiada");
        assert_eq!(snoozed(Lang::PtBr, 1), "· 1 adiada");
        assert_eq!(snoozed(Lang::PtBr, 3), "· 3 adiadas");
    }

    fn weeks(interval: u8, days: &[Weekday]) -> Recurrence {
        Recurrence::EveryWeeks {
            interval,
            days: WeekdaySet::from_days(days),
        }
    }

    #[test]
    fn rule_labels_en_and_pt() {
        use Weekday::{Friday, Monday, Thursday, Wednesday};
        let cases = [
            (Recurrence::EveryDays(1), "every day", "todo dia"),
            (Recurrence::EveryDays(3), "every 3 days", "a cada 3 dias"),
            (weeks(1, &[Friday]), "every Fri", "toda semana: sex"),
            (
                weeks(1, &[Thursday, Monday]),
                "every Mon Thu",
                "toda semana: seg e qui",
            ),
            (
                weeks(1, &[Monday, Wednesday, Friday]),
                "every Mon Wed Fri",
                "toda semana: seg, qua e sex",
            ),
            (
                weeks(2, &[Friday]),
                "every 2 weeks on Fri",
                "a cada 2 semanas: sex",
            ),
            (
                weeks(3, &[Monday, Thursday]),
                "every 3 weeks on Mon Thu",
                "a cada 3 semanas: seg e qui",
            ),
            (
                Recurrence::Monthly { day: 1 },
                "monthly on the 1st",
                "todo mês no dia 1",
            ),
            (
                Recurrence::Monthly { day: 2 },
                "monthly on the 2nd",
                "todo mês no dia 2",
            ),
            (
                Recurrence::Monthly { day: 3 },
                "monthly on the 3rd",
                "todo mês no dia 3",
            ),
            (
                Recurrence::Monthly { day: 4 },
                "monthly on the 4th",
                "todo mês no dia 4",
            ),
            (
                Recurrence::Monthly { day: 11 },
                "monthly on the 11th",
                "todo mês no dia 11",
            ),
            (
                Recurrence::Monthly { day: 12 },
                "monthly on the 12th",
                "todo mês no dia 12",
            ),
            (
                Recurrence::Monthly { day: 13 },
                "monthly on the 13th",
                "todo mês no dia 13",
            ),
            (
                Recurrence::Monthly { day: 21 },
                "monthly on the 21st",
                "todo mês no dia 21",
            ),
            (
                Recurrence::Monthly { day: 22 },
                "monthly on the 22nd",
                "todo mês no dia 22",
            ),
            (
                Recurrence::Monthly { day: 23 },
                "monthly on the 23rd",
                "todo mês no dia 23",
            ),
            (
                Recurrence::Monthly { day: 31 },
                "monthly on the 31st",
                "todo mês no dia 31",
            ),
        ];
        for (rule, en, pt) in cases {
            assert_eq!(rule_label(Lang::En, rule), en, "{rule:?}");
            assert_eq!(rule_label(Lang::PtBr, rule), pt, "{rule:?}");
        }
    }

    #[test]
    fn weekend_rules_read_without_a_gendered_article() {
        use Weekday::{Saturday, Sunday};
        assert_eq!(
            rule_label(Lang::PtBr, weeks(1, &[Saturday, Sunday])),
            "toda semana: sáb e dom"
        );
    }

    proptest! {
        #[test]
        fn every_rule_label_parses_back_to_its_rule(
            rule in arb_rule(),
            offset in 0i32..400,
        ) {
            let default_date = date(2026, 1, 1).saturating_add(jiff::Span::new().days(offset));
            for lang in [Lang::En, Lang::PtBr] {
                let label = rule_label(lang, rule);
                prop_assert_eq!(
                    tally_core::parse_rule(&label, default_date),
                    Some(rule),
                    "{:?} label {:?}",
                    lang,
                    label
                );
            }
        }
    }

    #[test]
    fn recurrence_copy_is_in_the_catalog() {
        assert_eq!(t_in(Lang::PtBr, "every day"), "todo dia");
        assert_eq!(t_in(Lang::PtBr, "every {} days"), "a cada {} dias");
        assert_eq!(t_in(Lang::PtBr, "every {}"), "toda semana: {}");
        assert_eq!(
            t_in(Lang::PtBr, "every {} weeks on {}"),
            "a cada {} semanas: {}"
        );
        assert_eq!(t_in(Lang::PtBr, "monthly on the {}"), "todo mês no dia {}");
        assert_eq!(t_in(Lang::PtBr, "next on {}"), "próxima em {}");
        assert_eq!(
            t_in(Lang::PtBr, "Completed “{}” · next on {}"),
            "Concluída “{}” · próxima em {}"
        );
        assert_eq!(
            t_in(Lang::PtBr, "Dropped “{}” · next on {}"),
            "Descartada “{}” · próxima em {}"
        );
        assert_eq!(
            t_in(Lang::PtBr, " (skipped dates already passed)"),
            " (datas já passadas foram puladas)"
        );
        assert_eq!(
            t_in(Lang::PtBr, "its {} block is full {}"),
            "o bloco {} está cheio {}"
        );
        assert_eq!(t_in(Lang::PtBr, "no {} block {}"), "sem bloco {} {}");
        assert_eq!(
            t_in(Lang::PtBr, "the {} block {} is {}, not {}"),
            "o bloco das {} {} é {}, não {}"
        );
        assert_eq!(
            t_in(Lang::PtBr, "its {} block {} does not take {} tasks"),
            "o bloco {} {} não aceita tarefas de {}"
        );
        assert_eq!(
            t_in(Lang::PtBr, "its {} block already ended"),
            "o bloco {} já terminou"
        );
        assert_eq!(t_in(Lang::PtBr, "on {}"), "em {}");
        assert_eq!(t_in(Lang::PtBr, "on Mon"), "na seg");
        assert_eq!(t_in(Lang::PtBr, "on Tue"), "na ter");
        assert_eq!(t_in(Lang::PtBr, "on Wed"), "na qua");
        assert_eq!(t_in(Lang::PtBr, "on Thu"), "na qui");
        assert_eq!(t_in(Lang::PtBr, "on Fri"), "na sex");
        assert_eq!(t_in(Lang::PtBr, "on Sat"), "no sáb");
        assert_eq!(t_in(Lang::PtBr, "on Sun"), "no dom");
    }

    #[test]
    fn pref_block_label_names_time_and_kind() {
        let pref = |start_min, kind| PreferredBlock { start_min, kind };
        assert_eq!(
            pref_block_label(Lang::En, pref(15 * 60, BlockKind::Admin)),
            "15:00 Admin"
        );
        assert_eq!(
            pref_block_label(Lang::En, pref(9 * 60 + 5, BlockKind::Deep)),
            "09:05 Deep"
        );
        assert_eq!(
            pref_block_label(Lang::PtBr, pref(15 * 60, BlockKind::Admin)),
            "15:00 Administrativo"
        );
    }

    fn arb_rule() -> impl Strategy<Value = Recurrence> {
        let all = [
            Weekday::Monday,
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
            Weekday::Saturday,
            Weekday::Sunday,
        ];
        prop_oneof![
            (1u16..=365).prop_map(Recurrence::EveryDays),
            (1u8..=52, 1u8..128).prop_map(move |(interval, bits)| {
                let days: Vec<Weekday> = all
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| bits & (1 << index) != 0)
                    .map(|(_, day)| *day)
                    .collect();
                weeks(interval, &days)
            }),
            (1u8..=31).prop_map(|day| Recurrence::Monthly { day }),
        ]
    }

    /// English words a rule label is built from; none may leak into Portuguese.
    const ENGLISH_WORDS: [&str; 15] = [
        "every", "day", "days", "week", "weeks", "on", "the", "monthly", "mon", "tue", "wed",
        "thu", "fri", "sat", "sun",
    ];

    proptest! {
        #[test]
        fn rule_label_is_never_empty(rule in arb_rule()) {
            prop_assert!(!rule_label(Lang::En, rule).trim().is_empty());
            prop_assert!(!rule_label(Lang::PtBr, rule).trim().is_empty());
        }

        #[test]
        fn portuguese_rule_label_has_no_english_words(rule in arb_rule()) {
            let label = rule_label(Lang::PtBr, rule);
            for word in label.split(|c: char| !c.is_alphanumeric()) {
                let lower = word.to_lowercase();
                prop_assert!(!ENGLISH_WORDS.contains(&lower.as_str()), "{label}");
                let ordinal = lower.trim_start_matches(|c: char| c.is_ascii_digit());
                prop_assert!(
                    ordinal.len() == lower.len() || ordinal.is_empty(),
                    "English ordinal in {label}"
                );
            }
        }
    }

    #[test]
    fn late_and_due_counts_agree_in_number_in_portuguese() {
        assert_eq!(t_in(Lang::PtBr, "{} late (singular)"), "{} atrasada");
        assert_eq!(t_in(Lang::PtBr, "{} due (singular)"), "{} vence");
        let late = |language, count| tn_in(language, count, "{} late", "{} late");
        assert_eq!(late(Lang::En, 1), "1 late");
        assert_eq!(late(Lang::PtBr, 1), "1 atrasada");
        assert_eq!(late(Lang::PtBr, 3), "3 atrasadas");
        let due = |language, count| tn_in(language, count, "{} due", "{} due");
        assert_eq!(due(Lang::En, 2), "2 due");
        assert_eq!(due(Lang::PtBr, 1), "1 vence");
        assert_eq!(due(Lang::PtBr, 4), "4 vencem");
        // "{} to chase" must not collide with the Week strip's "{} due".
        assert_eq!(t_in(Lang::PtBr, "{} to chase"), "cobrar {}");
    }

    #[test]
    fn plurals_follow_each_language() {
        let en = |n| tn_in(Lang::En, n, "{} task", "{} tasks");
        assert_eq!(
            [en(0), en(1), en(2)],
            ["0 tasks", "1 task", "2 tasks"].map(String::from)
        );
        let pt = |n| tn_in(Lang::PtBr, n, "{} task", "{} tasks");
        assert_eq!(
            [pt(0), pt(1), pt(2)],
            ["0 tarefa", "1 tarefa", "2 tarefas"].map(String::from)
        );
    }

    #[test]
    fn planning_counts_follow_language_plural_rules() {
        let blocks = |lang, n| tn_in(lang, n, "{} block", "{} blocks");
        assert_eq!(
            [
                blocks(Lang::En, 0),
                blocks(Lang::En, 1),
                blocks(Lang::En, 2)
            ],
            ["0 blocks", "1 block", "2 blocks"]
        );
        assert_eq!(
            [
                blocks(Lang::PtBr, 0),
                blocks(Lang::PtBr, 1),
                blocks(Lang::PtBr, 2)
            ],
            ["0 bloco", "1 bloco", "2 blocos"]
        );
    }

    #[test]
    fn chase_label_relative_en() {
        use super::{chase_label, waited_label};

        let today = date(2026, 12, 2);
        let chase = |day| chase_label(Lang::En, date(2026, 12, day), today);
        assert_eq!(chase(2), "chase today");
        assert_eq!(chase(3), "chase tomorrow");
        assert_eq!(chase(4), "chase Fri");
        assert_eq!(chase(12), "chase 12 Dec");
        assert_eq!(chase(1), "to chase since yesterday");
        assert_eq!(
            chase_label(Lang::En, date(2026, 11, 30), today),
            "to chase since Mon"
        );
        assert_eq!(
            chase_label(Lang::En, date(2026, 11, 20), today),
            "to chase since 20 Nov"
        );
        assert_eq!(waited_label(Lang::En, 10), "waiting 10 days");
        assert_eq!(waited_label(Lang::En, 1), "waiting 1 day");
    }

    #[test]
    fn list_due_label_is_calm_in_both_languages() {
        use super::list_due_label;

        let today = date(2026, 12, 2);
        let label = |lang, date| list_due_label(lang, date, today);
        let cases = [
            (date(2026, 12, 1), "From yesterday", "Desde ontem"),
            (date(2026, 11, 29), "From Sun", "Desde dom"),
            (date(2026, 11, 20), "From 20 Nov", "Desde 20 nov"),
            (date(2026, 12, 2), "Today", "Hoje"),
            (date(2026, 12, 3), "Tomorrow", "Amanhã"),
            (date(2026, 12, 6), "Sun", "Dom"),
            (date(2026, 12, 14), "14 Dec", "14 dez"),
        ];
        for (due, en, pt) in cases {
            assert_eq!(label(Lang::En, due), en);
            assert_eq!(label(Lang::PtBr, due), pt);
        }
        assert_eq!(
            label(Lang::En, date(2026, 11, 27)),
            "From Fri",
            "6 days late"
        );
    }

    #[test]
    fn relative_date_names_a_far_date_in_both_languages() {
        use super::relative_date;

        let today = date(2026, 12, 4);
        let far = date(2026, 9, 12);
        assert_eq!(relative_date(Lang::En, far, today), "12 Sep");
        assert_eq!(relative_date(Lang::PtBr, far, today), "12 set");
        assert_eq!(relative_date(Lang::En, date(2026, 12, 8), today), "Tue");
        assert_eq!(relative_date(Lang::PtBr, date(2026, 12, 8), today), "ter");
    }

    #[test]
    fn chase_label_pt_br() {
        use super::{chase_label, waited_label};

        let today = date(2026, 12, 2);
        let chase = |day| chase_label(Lang::PtBr, date(2026, 12, day), today);
        assert_eq!(chase(2), "cobrar hoje");
        assert_eq!(chase(3), "cobrar amanhã");
        assert_eq!(chase(4), "cobrar em sex");
        assert_eq!(chase(12), "cobrar em 12 dez");
        assert_eq!(chase(1), "cobrar desde ontem");
        assert_eq!(
            chase_label(Lang::PtBr, date(2026, 11, 30), today),
            "cobrar desde seg"
        );
        assert_eq!(
            chase_label(Lang::PtBr, date(2026, 11, 20), today),
            "cobrar desde 20 nov"
        );
        assert_eq!(waited_label(Lang::PtBr, 10), "aguardando há 10 dias");
        assert_eq!(waited_label(Lang::PtBr, 1), "aguardando há 1 dia");
    }

    #[test]
    fn weekday_names_are_public_and_localised() {
        use super::{weekday_long, weekday_short};
        use jiff::civil::Weekday;

        assert_eq!(weekday_long(Lang::En, Weekday::Friday), "Friday");
        assert_eq!(weekday_long(Lang::PtBr, Weekday::Friday), "sexta-feira");
        assert_eq!(weekday_short(Lang::PtBr, Weekday::Friday), "sex");
    }

    #[test]
    fn hours_read_as_whole_or_one_decimal_hours() {
        use super::{hours_label, week_totals_label};

        assert_eq!(hours_label(Lang::En, 300), "5 h");
        assert_eq!(hours_label(Lang::En, 150), "2.5 h");
        assert_eq!(hours_label(Lang::En, 0), "0 h");
        assert_eq!(hours_label(Lang::En, 100), "1.7 h");
        assert_eq!(
            hours_label(Lang::En, 59),
            "1 h",
            "rounds to one decimal, then drops .0"
        );
        assert_eq!(hours_label(Lang::PtBr, 150), "2,5 h");
        assert_eq!(
            t_in(Lang::PtBr, "Week: {} committed · {} flexible"),
            "Semana: {} comprometidas · {} flexíveis"
        );
        assert_eq!(
            week_totals_label(Lang::En, 300, 150),
            "Week: 5 h committed · 2.5 h flexible"
        );
        assert_eq!(
            week_totals_label(Lang::PtBr, 300, 150),
            "Semana: 5 h comprometidas · 2,5 h flexíveis"
        );
    }

    #[test]
    fn planning_carryover_translations_cover_counts_and_hints() {
        assert_eq!(t_in(Lang::PtBr, "h l week"), "h l semana");
        assert_eq!(
            tn_in(Lang::PtBr, 1, "{} task remaining", "{} tasks remaining"),
            "1 tarefa para triar"
        );
        assert_eq!(
            tn_in(Lang::PtBr, 2, "{} task remaining", "{} tasks remaining"),
            "2 tarefas para triar"
        );
    }

    #[test]
    fn relative_dates_read_as_days_then_weekdays_then_dates() {
        use super::{due_label, relative_date};

        let today = date(2026, 12, 2);
        let due = |lang, day| due_label(lang, date(2026, 12, day), today);
        assert_eq!(due(Lang::En, 1), "due yesterday");
        assert_eq!(due(Lang::En, 2), "due today");
        assert_eq!(due(Lang::En, 3), "due tomorrow");
        assert_eq!(due(Lang::En, 4), "due Fri");
        assert_eq!(
            due(Lang::En, 8),
            "due Tue",
            "six days ahead is still a weekday"
        );
        assert_eq!(due(Lang::En, 9), "due 9 Dec", "a week out is a date");
        assert_eq!(due(Lang::En, 12), "due 12 Dec");
        assert_eq!(
            due_label(Lang::En, date(2026, 11, 20), today),
            "due 20 Nov",
            "past beyond yesterday is a date"
        );
        assert_eq!(due(Lang::PtBr, 1), "vence ontem");
        assert_eq!(due(Lang::PtBr, 2), "vence hoje");
        assert_eq!(due(Lang::PtBr, 3), "vence amanhã");
        assert_eq!(due(Lang::PtBr, 4), "vence sex");
        assert_eq!(due(Lang::PtBr, 12), "vence 12 dez");
        // The scan counts a key as used only from literal `t_in` calls in these tests.
        assert_eq!(t_in(Lang::PtBr, "yesterday"), "ontem");
        assert_eq!(t_in(Lang::PtBr, "tomorrow"), "amanhã");
        assert_eq!(relative_date(Lang::En, date(2026, 12, 4), today), "Fri");
        assert_eq!(relative_date(Lang::En, date(2026, 12, 12), today), "12 Dec");
        assert_eq!(
            relative_date(Lang::PtBr, date(2026, 12, 3), today),
            "amanhã"
        );
    }

    #[test]
    fn dates_use_the_language() {
        assert_eq!(short_date(Lang::En, date(2026, 12, 3)), "3 Dec");
        assert_eq!(short_date(Lang::PtBr, date(2026, 12, 3)), "3 dez");
        assert_eq!(
            long_date(Lang::En, date(2026, 12, 1)),
            "Tuesday, 1 December"
        );
        assert_eq!(
            long_date(Lang::PtBr, date(2026, 12, 1)),
            "terça-feira, 1 de dezembro"
        );
        assert_eq!(
            long_date(Lang::PtBr, date(2026, 12, 5)),
            "sábado, 5 de dezembro"
        );
        assert_eq!(short_date(Lang::PtBr, date(2027, 1, 1)), "1 jan");
        let monday = date(2026, 11, 30).weekday();
        let sunday = date(2026, 12, 6).weekday();
        assert_eq!(weekday_short(Lang::En, monday), "Mon");
        assert_eq!(weekday_short(Lang::En, sunday), "Sun");
        assert_eq!(weekday_short(Lang::PtBr, monday), "seg");
        assert_eq!(
            weekday_short(Lang::PtBr, date(2026, 12, 5).weekday()),
            "sáb"
        );
        assert_eq!(weekday_short(Lang::PtBr, sunday), "dom");
    }

    /// Which source language a scanned file is written in.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Syntax {
        Rust,
        Swift,
    }

    /// Reads one string literal at the start of `text` (after whitespace); returns it and the rest.
    ///
    /// A Swift interpolation (`\(...)`) or multi-line literal (`"""`) is not a plain literal, so
    /// it reads as `None`, like any other key the scan cannot see through.
    fn literal(text: &str, syntax: Syntax) -> Option<(String, &str)> {
        let rest = text.trim_start().strip_prefix('"')?;
        if syntax == Syntax::Swift && rest.starts_with("\"\"") {
            return None;
        }
        let mut out = String::new();
        let mut chars = rest.char_indices();
        while let Some((at, c)) = chars.next() {
            match c {
                '"' => return Some((out, &rest[at + 1..])),
                '\\' => match chars.next()?.1 {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    '(' if syntax == Syntax::Swift => return None,
                    'u' if syntax == Syntax::Swift => {
                        let (_, '{') = chars.next()? else { return None };
                        let mut hex = String::new();
                        loop {
                            match chars.next()?.1 {
                                '}' => break,
                                digit => hex.push(digit),
                            }
                        }
                        out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    }
                    other => out.push(other),
                },
                other => out.push(other),
            }
        }
        None
    }

    /// Key literals of calls to the identifier `name` in `source`, plus a `line: text` entry for
    /// every call whose key argument is not a plain `"..."` literal (a variable, a constant,
    /// `concat!`, a raw string, a Swift interpolation, ...), since the catalog scan could not see
    /// through those. A Swift `func name(` declaration is not a call.
    fn calls(
        source: &str,
        syntax: Syntax,
        name: &str,
        skip: usize,
        literals: usize,
    ) -> (Vec<String>, Vec<String>) {
        let mut found = Vec::new();
        let mut violations = Vec::new();
        let pattern = format!("{name}(");
        for (at, _) in source.match_indices(&pattern) {
            let before = source[..at].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            if syntax == Syntax::Swift && source[..at].trim_end().ends_with("func") {
                continue;
            }
            let line = source[..at].matches('\n').count() + 1;
            let mut rest = &source[at + pattern.len()..];
            let mut ok = true;
            for _ in 0..skip {
                let Some((_, after)) = rest.split_once(',') else {
                    ok = false;
                    break;
                };
                rest = after;
            }
            for index in 0..literals {
                if !ok {
                    break;
                }
                if index > 0 {
                    let Some(after) = rest.trim_start().strip_prefix(',') else {
                        ok = false;
                        break;
                    };
                    rest = after;
                }
                let Some((text, after)) = literal(rest, syntax) else {
                    ok = false;
                    break;
                };
                found.push(text);
                rest = after;
            }
            if !ok {
                violations.push(format!("{line}: {name}( needs plain string-literal keys"));
            }
        }
        (found, violations)
    }

    /// `source` with Swift comments blanked out (newlines kept, so line numbers still match), so
    /// an example such as `L("Save")` in a doc comment is neither a use nor a requirement.
    fn strip_swift_comments(source: &str) -> String {
        let mut out = String::with_capacity(source.len());
        let mut chars = source.chars().peekable();
        let mut in_string = false;
        while let Some(c) = chars.next() {
            if in_string {
                out.push(c);
                match c {
                    '\\' => out.extend(chars.next()),
                    '"' | '\n' => in_string = false,
                    _ => {}
                }
                continue;
            }
            match (c, chars.peek()) {
                ('"', _) => {
                    in_string = true;
                    out.push(c);
                }
                ('/', Some('/')) => {
                    while chars.peek().is_some_and(|&next| next != '\n') {
                        chars.next();
                    }
                }
                ('/', Some('*')) => {
                    chars.next();
                    let mut previous = ' ';
                    for inner in chars.by_ref() {
                        if inner == '\n' {
                            out.push('\n');
                        }
                        if previous == '*' && inner == '/' {
                            break;
                        }
                        previous = inner;
                    }
                }
                _ => out.push(c),
            }
        }
        out
    }

    /// `use ... t as x` style aliases of the translation functions, as `line: text` entries.
    fn aliases(source: &str) -> Vec<String> {
        let mut out = Vec::new();
        for (index, line) in source.lines().enumerate() {
            let words: Vec<&str> = line
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .filter(|word| !word.is_empty())
                .collect();
            let aliased = words.windows(2).any(|pair| {
                pair[1] == "as" && ["t", "tf", "tn", "t_in", "tf_in", "tn_in"].contains(&pair[0])
            });
            if aliased {
                out.push(format!("{}: alias of a translation function", index + 1));
            }
        }
        out
    }

    #[test]
    fn scanner_rejects_non_literal_keys_and_aliases() {
        let rust = |source, name, skip, literals| calls(source, Syntax::Rust, name, skip, literals);
        let (_, bad) = rust("fn f() { t(name); }", "t", 0, 1);
        assert_eq!(bad.len(), 1);
        for source in ["t(CONST)", "t(r\"raw\")", "t(concat!(\"a\", \"b\"))"] {
            assert_eq!(rust(source, "t", 0, 1).1.len(), 1, "{source}");
        }
        assert_eq!(rust("tn_in(l, 2, x, \"b\")", "tn_in", 2, 2).1.len(), 1);
        let (keys, bad) = rust("tn_in(l, n, \"a\", \"b\")", "tn_in", 2, 2);
        assert_eq!((keys, bad.len()), (vec!["a".into(), "b".into()], 0));
        assert_eq!(rust("x.set(1); at(2)", "t", 0, 1).1.len(), 0);
        assert_eq!(aliases("use crate::i18n::{t as tr};").len(), 1);
        assert_eq!(aliases("use crate::i18n::t;").len(), 0);
    }

    #[test]
    fn swift_scanner_reads_plain_literals_only() {
        let swift = |source, name, skip, literals| {
            calls(
                &strip_swift_comments(source),
                Syntax::Swift,
                name,
                skip,
                literals,
            )
        };
        let (keys, bad) = swift("Text(L(\"Save\")); URL(x)", "L", 0, 1);
        assert_eq!((keys, bad.len()), (vec!["Save".into()], 0));
        let (keys, bad) = swift("LF(\n    \"Moved to {}\",\n    name)", "LF", 0, 1);
        assert_eq!((keys, bad.len()), (vec!["Moved to {}".into()], 0));
        let (keys, bad) = swift("LN(count, \"{} task\", \"{} tasks\")", "LN", 1, 2);
        assert_eq!(keys, vec!["{} task".to_owned(), "{} tasks".to_owned()]);
        assert_eq!(bad.len(), 0);
        let (keys, _) = swift("L(\"\\u{2318}\\\"q\\\"\")", "L", 0, 1);
        assert_eq!(keys, vec!["\u{2318}\"q\"".to_owned()]);
        for source in ["L(name)", "L(\"Hi \\(name)\")", "L(\"\"\"\nx\n\"\"\")"] {
            assert_eq!(swift(source, "L", 0, 1).1.len(), 1, "{source}");
        }
        let declaration = "public func L(_ english: String) -> String {}";
        assert_eq!(swift(declaration, "L", 0, 1), (vec![], vec![]));
        let commented = "// L(\"Gone\")\n/* L(\"Gone\") */ let url = \"a//b\"; L(\"Kept\")";
        assert_eq!(swift(commented, "L", 0, 1).0, vec!["Kept".to_owned()]);
    }

    fn source_files(dir: &Path, extension: &str, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                source_files(&path, extension, out);
            } else if path.extension().is_some_and(|ext| ext == extension) {
                out.push(path);
            }
        }
    }

    /// What the sources ask of the catalog.
    #[derive(Default)]
    struct Scan {
        /// Keys some source (or this file's tests) uses: an entry nobody uses is stale.
        used: BTreeSet<String>,
        /// Keys a call site translates: each must have an entry.
        needed: BTreeSet<String>,
        /// Calls the scan could not read, as `path:line: text`.
        violations: Vec<String>,
    }

    const RUST_CALLS: [(&str, usize, usize); 7] = [
        ("t", 0, 1),
        ("tf", 0, 1),
        ("journal_notice", 0, 1),
        ("tn", 1, 2),
        ("t_in", 1, 1),
        ("tf_in", 1, 1),
        ("tn_in", 2, 2),
    ];
    const SWIFT_CALLS: [(&str, usize, usize); 3] = [("L", 0, 1), ("LF", 0, 1), ("LN", 1, 2)];

    impl Scan {
        fn file(&mut self, path: &Path, syntax: Syntax) {
            let raw = std::fs::read_to_string(path).unwrap();
            let shown = path.display();
            if path.ends_with("tally-viewmodel/src/i18n.rs") {
                // The implementation itself passes variables through; only this file's own
                // tests count, and only to keep entries in use until real call sites exist.
                let (_, tests) = raw.split_once("#[cfg(test)]").unwrap();
                for (name, skip, literals) in [("t_in", 1, 1), ("tn_in", 2, 2)] {
                    self.used
                        .extend(calls(tests, Syntax::Rust, name, skip, literals).0);
                }
                return;
            }
            if path.ends_with("tally-ffi/src/i18n.rs") {
                // The bridge's translator for Swift: it passes Swift's keys through.
                return;
            }
            let (source, names) = match syntax {
                Syntax::Rust => (raw, &RUST_CALLS[..]),
                Syntax::Swift => (strip_swift_comments(&raw), &SWIFT_CALLS[..]),
            };
            for &(name, skip, literals) in names {
                let (found, bad) = calls(&source, syntax, name, skip, literals);
                self.needed.extend(found.iter().cloned());
                self.used.extend(found);
                self.violations
                    .extend(bad.into_iter().map(|bad| format!("{shown}:{bad}")));
            }
            if syntax == Syntax::Rust {
                self.violations.extend(
                    aliases(&source)
                        .into_iter()
                        .map(|bad| format!("{shown}:{bad}")),
                );
            }
        }
    }

    /// The copy pass (goal 7): every new or reworded string is in both locales, and a
    /// notice or info message starts with a capital in English and Portuguese alike.
    #[test]
    fn copy_pass_strings_are_translated_and_notices_are_sentence_case() {
        let pairs = [
            ("Undid: {}", "Desfeito: {}"),
            ("Redid: {}", "Refeito: {}"),
            ("Backed up to {}", "Backup salvo em {}"),
            (
                "Past days are read-only. Nothing was changed.",
                "Dias passados são somente leitura. Nada foi alterado.",
            ),
            (
                "No swap fits today. Defer instead.",
                "Nenhuma troca cabe hoje. Adie em vez disso.",
            ),
            (
                "No compatible block today or tomorrow. Left unplanned.",
                "Nenhum bloco compatível hoje ou amanhã. Ficou fora do plano.",
            ),
            (
                "No free 60-minute slot left today.",
                "Não há horário livre de 60 minutos hoje.",
            ),
            (
                "No block today can take this task.",
                "Nenhum bloco de hoje comporta esta tarefa.",
            ),
            ("Select a task first.", "Selecione uma tarefa primeiro."),
            ("↵ keep", "↵ manter"),
            ("↵ details", "↵ detalhes"),
            ("j / k move", "j / k mover"),
            ("r resume", "r retomar"),
            ("p chase later", "p cobrar depois"),
            ("When", "Quando"),
            ("Where", "Onde"),
            ("Who", "Quem"),
            (
                "Due is when you plan to work on it.",
                "O vencimento é quando você pretende trabalhar nela.",
            ),
            (
                "Hard due is the date it must be finished by.",
                "O vencimento fixo é a data limite para concluir.",
            ),
            ("Move to folder", "Mover para a pasta"),
            (
                "Its projects move to No folder.",
                "Os projetos dela passam para Sem pasta.",
            ),
            ("Sage", "Sálvia"),
            ("Teal", "Verde-azulado"),
            ("Ochre", "Ocre"),
            ("Slate blue", "Azul-ardósia"),
            ("Plum", "Ameixa"),
            ("Graphite", "Grafite"),
            ("Olive", "Oliva"),
            (
                "type to filter · arrows move · ← no icon · ↵ assign · esc cancel",
                "digite para filtrar · setas movem · ← sem ícone · ↵ atribuir · esc cancelar",
            ),
        ];
        for (en, pt) in pairs {
            assert_eq!(t_in(Lang::PtBr, en), pt, "{en}");
            assert_eq!(t_in(Lang::En, en), en);
        }
        for en in [
            "Undid: {}",
            "Redid: {}",
            "Backed up to {}",
            "Past days are read-only. Nothing was changed.",
            "No swap fits today. Defer instead.",
            "No free 60-minute slot left today.",
        ] {
            assert!(en.chars().next().unwrap().is_uppercase(), "{en}");
            let translated = t_in(Lang::PtBr, en);
            assert!(
                translated.chars().next().unwrap().is_uppercase(),
                "{translated}"
            );
        }
        for old in [
            "undid: {}",
            "redid: {}",
            "backed up to {}",
            "past dates are read-only; nothing was changed",
            "no swap fits today; defer instead",
            "↵ accept",
            "File under",
            "Dates",
            "Organization",
            "Assignment",
        ] {
            assert!(
                !PT_BR.iter().any(|&(key, _)| key == old),
                "stale key {old:?} still in the catalog"
            );
        }
    }

    #[test]
    fn calendar_strings_have_pt_br() {
        assert_eq!(t_in(Lang::PtBr, "continued"), "continuação");
        assert_eq!(t_in(Lang::PtBr, "continues after"), "continua depois");
        assert_eq!(t_in(Lang::PtBr, "All day"), "Dia todo");
    }

    #[test]
    fn catalog_matches_the_source() {
        // The catalog serves this crate, the app orchestration, the bridge and the SwiftUI app,
        // so every tree counts: a key used only in Swift or `tally-shell` must not read as
        // unused, nor one used only here as missing.
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut scan = Scan {
            used: JOURNAL_LABELS.iter().map(|label| (*label).into()).collect(),
            ..Scan::default()
        };
        for (root, syntax) in [
            ("src", Syntax::Rust),
            ("../tally-shell/src", Syntax::Rust),
            ("../tally-ffi/src", Syntax::Rust),
            ("../../apps/macos/TallyUI/Sources", Syntax::Swift),
            ("../../apps/macos/App/Sources", Syntax::Swift),
        ] {
            let root = manifest.join(root);
            assert!(root.is_dir(), "i18n scan root missing: {}", root.display());
            let mut files = Vec::new();
            let extension = if syntax == Syntax::Rust {
                "rs"
            } else {
                "swift"
            };
            source_files(&root, extension, &mut files);
            for path in files {
                scan.file(&path, syntax);
            }
        }
        let Scan {
            used,
            needed,
            violations,
        } = scan;
        assert!(
            violations.is_empty(),
            "unscannable i18n calls: {violations:#?}"
        );
        let keys: Vec<&str> = PT_BR.iter().map(|&(key, _)| key).collect();
        assert!(
            keys.windows(2).all(|pair| pair[0] < pair[1]),
            "PT_BR must be sorted by English key (byte order) with no duplicates"
        );
        let missing: Vec<&String> = needed
            .iter()
            .filter(|text| !keys.contains(&text.as_str()))
            .collect();
        assert!(missing.is_empty(), "missing from PT_BR: {missing:#?}");
        let unused: Vec<&str> = keys
            .iter()
            .copied()
            .filter(|key| !used.contains(*key))
            .collect();
        assert!(unused.is_empty(), "unused PT_BR keys: {unused:#?}");
        for (en, pt) in PT_BR {
            assert_eq!(
                en.matches("{}").count(),
                pt.matches("{}").count(),
                "placeholder mismatch: {en:?}"
            );
        }
    }
}
