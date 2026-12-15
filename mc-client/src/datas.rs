//! Datas civis sem biblioteca de calendário: o dia civil a partir dos dias desde 1970 (baú de Natal) e as datas
//! da ficha do Mush, sempre no horário de Brasília (UTC−3 fixo, sem horário de verão desde 2019).

use std::fmt::Write as _;

/// Brasília em relação ao UTC, em milissegundos.
const BRT_MS: i64 = -3 * 3600 * 1000;
const DIA_MS: i64 = 86_400_000;
/// 01/01/2100 (ms): data da API depois disso é tratada como desconhecida.
pub(crate) const MS_2100: i64 = 4_102_444_800_000;

/// Data civil (ano, mês, dia) a partir de dias desde 1970-01-01 (o `civil_from_days` de Howard Hinnant).
pub(crate) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// "dd/mm/aaaa" em Brasília para um instante em milissegundos desde 1970 (UTC).
pub(crate) fn data_brt(ms: i64) -> String {
    let (a, m, d) = civil_from_days(ms.saturating_add(BRT_MS).div_euclid(DIA_MS));
    format!("{d:02}/{m:02}/{a}")
}

/// Quanto tempo se passou, sem o "há": "12 s", "4 min", "3 h", "1 dia", "3 dias". Escreve em `out` (sem alocar com
/// capacidade de sobra: o rodapé da busca é refeito a cada segundo).
pub(crate) fn ha_quanto(out: &mut String, segundos: u64) {
    let _ = match segundos {
        s if s < 60 => write!(out, "{s} s"),
        s if s < 3600 => write!(out, "{} min", s / 60),
        s if s < 86_400 => write!(out, "{} h", s / 3600),
        s if s < 2 * 86_400 => write!(out, "1 dia"),
        s => write!(out, "{} dias", s / 86_400),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dias_civis() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19358), (2023, 1, 1));
        assert_eq!(civil_from_days(19723 + 359), (2024, 12, 25));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }

    #[test]
    fn data_em_brasilia() {
        // 24/07/2025 03:00 UTC = meia-noite em Brasília.
        assert_eq!(data_brt(1_753_326_000_000), "24/07/2025");
        // Um minuto antes ainda é o dia 23 em Brasília (já é 24 no UTC).
        assert_eq!(data_brt(1_753_326_000_000 - 60_000), "23/07/2025");
    }

    #[test]
    fn quanto_tempo() {
        let t = |s: u64| {
            let mut b = String::new();
            ha_quanto(&mut b, s);
            b
        };
        assert_eq!((t(0), t(59), t(60), t(3599)), ("0 s".into(), "59 s".into(), "1 min".into(), "59 min".into()));
        assert_eq!((t(3600), t(86_399), t(86_400), t(3 * 86_400 + 5)), ("1 h".into(), "23 h".into(), "1 dia".into(), "3 dias".into()));
    }
}
