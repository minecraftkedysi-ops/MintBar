//! Arama kutusunda hesap ve para: "3x5", "200+%10", "100 dolar", "3x5 euro tl".
use crate::start::fold;

/// Kurlar: (kod, bir biriminin TL karşılığı).
pub type Rates = Vec<(String, f64)>;

#[derive(Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub note: String,
    pub copy: String,
}

const NAMES: [(&str, &str); 14] = [
    ("dolar", "USD"),
    ("euro", "EUR"),
    ("avro", "EUR"),
    ("lira", "TRY"),
    ("turk", "TRY"),
    ("tl", "TRY"),
    ("sterlin", "GBP"),
    ("pound", "GBP"),
    ("frank", "CHF"),
    ("yen", "JPY"),
    ("ruble", "RUB"),
    ("riyal", "SAR"),
    ("dirhem", "AED"),
    ("manat", "AZN"),
];
/// Kendiliğinden gösterilen karşılıklar.
const USUAL: [&str; 3] = ["USD", "EUR", "TRY"];

fn currency(word: &str, rates: &Rates) -> Option<String> {
    if let Some((_, code)) = NAMES.iter().find(|(n, _)| if *n == "tl" { word == *n } else { word.starts_with(n) }) {
        return Some(code.to_string());
    }
    let code = word.to_uppercase();
    (code == "TRY" || rates.iter().any(|r| r.0 == code)).then_some(code)
}

/// Hesap ya da para değilse boş döner.
pub fn solve(text: &str, rates: &Rates) -> Vec<Line> {
    let clean = fold(text).replace('$', " usd ").replace('€', " eur ").replace('₺', " tl ").replace('£', " gbp ");
    // Sondaki sözcükler para birimi; başta da olabilir ("$100")
    let (mut sum, mut words) = (String::new(), vec![]);
    let mut word = String::new();
    let mut before = ' ';
    let mut suffix = false; // "usd'yi": kesmeden sonrası ek
    for c in clean.chars().chain([' ']) {
        suffix = if suffix { c.is_alphabetic() } else { matches!(c, '\'' | '’') };
        let c = if suffix { ' ' } else { c };
        let times = c == 'x' && word.is_empty() && (before.is_ascii_digit() || before == ')' || before == '%');
        if c.is_alphabetic() && !times {
            word.push(c);
        } else {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            sum.push(if times { '*' } else { c });
        }
        if !c.is_whitespace() {
            before = c;
        }
    }
    const FILLERS: [&str; 22] = [
        "kac", "ne", "kadar", "eder", "ediyor", "to", "in", "den", "dan", "ten", "tan", "ya", "ye", "a", "e", "i", "u", "si", "lik", "olarak", "para", "yapar",
    ];
    let mut coins = vec![];
    for w in &words {
        match currency(w, rates) {
            Some(c) if coins.last() != Some(&c) => coins.push(c),
            Some(_) => {}
            None if FILLERS.contains(&w.as_str()) => {}
            None => return vec![], // başka bir şey aranıyor
        }
    }
    let sum = sum.replace(['?', '='], " ");
    let sum = sum.trim();
    let math = sum.trim_start_matches('-').contains(['+', '-', '*', '/', '^', '%', '×', '÷', ':', '(']);
    if !math && coins.is_empty() {
        return vec![];
    }
    let Some(v) = value(sum).filter(|v| v.is_finite()) else { return vec![] };
    let mut lines = vec![];
    if math {
        lines.push(Line { text: format!("= {}", show(v, 8)), note: "Sonuç".into(), copy: show(v, 8) });
    }
    let worth = |code: &str| if code == "TRY" { Some(1.0) } else { rates.iter().find(|r| r.0 == code).map(|r| r.1) };
    let mut change = |from: &str, to: &str| {
        if let (Some(a), Some(b)) = (worth(from), worth(to)) {
            let r = v * a / b;
            lines.push(Line { text: format!("{} {} = {} {}", show(v, 2), sign(from), show(r, 2), sign(to)), note: "Merkez Bankası".into(), copy: show(r, 2) });
        }
    };
    match &coins[..] {
        [] => {
            change("USD", "TRY");
            change("EUR", "TRY");
            change("TRY", "USD");
        }
        [one] => USUAL.iter().filter(|u| *u != one).rev().for_each(|to| change(one, to)),
        [from, rest @ ..] => rest.iter().for_each(|to| change(from, to)),
    }
    if !coins.is_empty() && lines.len() > 1 && math {
        lines.rotate_left(1); // para sorulduysa Enter onu kopyalasın
    }
    lines
}

fn sign(code: &str) -> &str {
    match code {
        "TRY" => "TL",
        "USD" => "dolar",
        "EUR" => "euro",
        "GBP" => "sterlin",
        c => c,
    }
}

/// 1234567.5 → "1.234.567,5"
fn show(v: f64, digits: usize) -> String {
    let text = format!("{:.*}", digits, v.abs());
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let part = if digits > 2 { part.trim_end_matches('0') } else if part.chars().all(|c| c == '0') { "" } else { part };
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    if !part.is_empty() {
        out = format!("{out},{part}");
    }
    if v < 0.0 && out != "0" { format!("-{out}") } else { out }
}

/// "1.250,50", "1,5", "1.5"; noktadan sonra tam üç hane binliktir.
fn number(s: &str) -> Option<f64> {
    let dots = s.matches('.').count();
    let commas = s.matches(',').count();
    let plain = if commas == 1 && (dots == 0 || s.rfind(',') > s.rfind('.')) {
        s.replace('.', "").replace(',', ".")
    } else if commas > 0 {
        s.replace(',', "")
    } else {
        let parts: Vec<&str> = s.split('.').collect();
        let thousands = dots > 0 && (1..=3).contains(&parts[0].len()) && parts[0] != "0" && parts[1..].iter().all(|p| p.len() == 3);
        if thousands { s.replace('.', "") } else { s.to_string() }
    };
    plain.parse().ok()
}

struct Reader<'a> {
    text: &'a [char],
    at: usize,
    depth: u32,
}

fn value(s: &str) -> Option<f64> {
    let text: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    // "12 34" iki ayrı sayıdır, birleştirip hesaplama
    let split = s.split_whitespace().zip(s.split_whitespace().skip(1));
    if split.into_iter().any(|(a, b)| a.ends_with(|c: char| c.is_ascii_digit()) && b.starts_with(|c: char| c.is_ascii_digit())) {
        return None;
    }
    let mut r = Reader { text: &text, at: 0, depth: 0 };
    let v = r.sum()?;
    (r.at == text.len()).then_some(v)
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?.0;
        while let Some(c @ ('+' | '-')) = self.peek() {
            self.at += 1;
            let (mut b, percent) = self.product()?;
            if percent {
                b *= v; // 200 + %10
            }
            v = if c == '+' { v + b } else { v - b };
        }
        Some(v)
    }

    fn product(&mut self) -> Option<(f64, bool)> {
        let (mut v, mut percent) = self.power()?;
        while let Some(c @ ('*' | '/' | '×' | '÷' | ':')) = self.peek() {
            self.at += 1;
            let b = self.power()?.0;
            v = if matches!(c, '*' | '×') { v * b } else { v / b };
            percent = false;
        }
        Some((v, percent))
    }

    fn power(&mut self) -> Option<(f64, bool)> {
        let (v, percent) = self.one()?;
        if self.peek() == Some('^') {
            self.at += 1;
            return Some((v.powf(self.power()?.0), false));
        }
        Some((v, percent))
    }

    fn one(&mut self) -> Option<(f64, bool)> {
        match self.peek()? {
            '-' | '+' if self.depth > 60 => None,
            c @ ('-' | '+') => {
                self.at += 1;
                self.depth += 1;
                let v = self.one()?.0;
                self.depth -= 1;
                Some((if c == '-' { -v } else { v }, false))
            }
            '%' => {
                self.at += 1;
                Some((self.digits()? / 100.0, true))
            }
            '(' if self.depth <= 60 => {
                self.at += 1;
                self.depth += 1;
                let v = self.sum()?;
                self.depth -= 1;
                (self.peek()? == ')').then(|| self.at += 1)?;
                Some((v, false))
            }
            _ => {
                let v = self.digits()?;
                if self.peek() == Some('%') {
                    self.at += 1;
                    return Some((v / 100.0, true));
                }
                Some((v, false))
            }
        }
    }

    fn digits(&mut self) -> Option<f64> {
        let from = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.' || c == ',') {
            self.at += 1;
        }
        number(&self.text[from..self.at].iter().collect::<String>())
    }
}

/// Merkez Bankası'nın günlük kur dosyası → kurlar.
pub fn read_rates(xml: &str) -> Rates {
    let inner = |s: &str, tag: &str| -> Option<String> {
        let from = s.find(&format!("<{tag}>"))? + tag.len() + 2;
        Some(s[from..].split('<').next()?.trim().to_string())
    };
    xml.split("<Currency ")
        .skip(1)
        .filter_map(|c| {
            let code = c.split("CurrencyCode=\"").nth(1)?.split('"').next()?.to_string();
            let n = |tag| inner(c, tag)?.parse::<f64>().ok();
            let worth = (n("ForexBuying")? + n("ForexSelling")?) / 2.0 / n("Unit")?;
            (code.len() == 3 && worth > 0.0 && worth.is_finite()).then_some((code, worth))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(s: &str) -> String {
        let rates = vec![("USD".into(), 50.0), ("EUR".into(), 60.0), ("JPY".into(), 0.3)];
        solve(s, &rates).first().map_or(String::new(), |l| l.copy.clone())
    }

    #[test]
    fn sums() {
        for (s, want) in [
            ("3x5", "15"), ("3 x 5", "15"), ("450*1,2", "540"), ("1.250,50+1", "1.251,5"), ("3.500/2", "1.750"), ("1.5*2", "3"),
            ("200+%10", "220"), ("200-10%", "180"), ("50*%20", "10"), ("(2+3)x4", "20"), ("2^3^2", "512"), ("-4+1", "-3"), ("10/4", "2,5"),
            ("1/0", ""), ("3x", ""), ("12", ""), ("rapor 2026", ""), ("12 34 + 1", ""), ("x5", ""), ("(((", ""), ("2026-12.pdf", ""),
        ] {
            assert_eq!(first(s), want, "{s}");
        }
    }

    #[test]
    fn money() {
        for (s, want) in [
            ("100 dolar", "5.000"), ("$100", "5.000"), ("100 dolar kaç euro", "83,33"), ("5000 tl usd", "100"), ("100 usd'yi tl'ye", "5.000"),
            ("1000 yen tl", "300"), ("100 elma", ""), ("euro truck 2", ""), ("dolar", ""),
        ] {
            assert_eq!(first(s), want, "{s}");
        }
        let rates = vec![("USD".into(), 50.0), ("EUR".into(), 60.0)];
        let all: Vec<String> = solve("3x5", &rates).into_iter().map(|l| l.text).collect();
        assert_eq!(all, ["= 15", "15 dolar = 750 TL", "15 euro = 900 TL", "15 TL = 0,30 dolar"]);
        assert_eq!(solve("3x5 dolar tl", &rates)[0].copy, "750");
    }

    #[test]
    fn bank_file() {
        let xml = "<Currency Kod=\"JPY\" CurrencyCode=\"JPY\"><Unit>100</Unit><ForexBuying>30</ForexBuying><ForexSelling>32</ForexSelling></Currency><Currency CurrencyCode=\"XDR\"><Unit>1</Unit><ForexBuying/></Currency>";
        assert_eq!(read_rates(xml), [("JPY".to_string(), 0.31)]);
    }
}
