//! Conjunto de seções numa grade em volta da câmera, sem hash: a lista do `setupTerrain`
//! (as seções que a BFS alcançou) e as marcas da própria BFS. Guarda também a ordem de entrada, para quem percorre
//! só as seções do conjunto (o renderer) não varrer todas as carregadas. `reset` reaproveita a memória.

type Key = (i32, i32, i32);

/// Grade de colunas `(2r + 1)²` centrada em `(ox, oz)`, 16 seções de altura cada.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SectionSet {
    ox: i32,
    oz: i32,
    r: i32,
    w: i32,
    bits: Vec<bool>,
    /// As seções na ordem em que entraram.
    keys: Vec<Key>,
}

impl SectionSet {
    /// Vazio, cobrindo `r` colunas para cada lado de `(cx, cz)`.
    pub fn new(cx: i32, cz: i32, r: i32) -> Self {
        let mut s = Self::default();
        s.reset(cx, cz, r);
        s
    }

    /// Vazio de novo, numa grade nova, sem alocar quando a memória de antes basta.
    pub fn reset(&mut self, cx: i32, cz: i32, r: i32) {
        let r = r.max(0);
        let w = 2 * r + 1;
        (self.ox, self.oz, self.r, self.w) = (cx, cz, r, w);
        self.bits.clear();
        self.bits.resize((w * w * 16) as usize, false);
        self.keys.clear();
    }

    /// Índice da coluna (sem a altura) dentro da grade.
    pub fn column(&self, cx: i32, cz: i32) -> Option<usize> {
        let (dx, dz) = (cx - self.ox + self.r, cz - self.oz + self.r);
        (dx >= 0 && dz >= 0 && dx < self.w && dz < self.w).then(|| (dx * self.w + dz) as usize)
    }

    /// Lado da grade em colunas e a coluna do canto (para percorrer as colunas).
    pub fn bounds(&self) -> (i32, i32, i32) {
        (self.ox - self.r, self.oz - self.r, self.w)
    }

    fn index(&self, k: &Key) -> Option<usize> {
        if !(0..16).contains(&k.1) {
            return None;
        }
        self.column(k.0, k.2).map(|c| c * 16 + k.1 as usize)
    }

    pub fn contains(&self, k: &Key) -> bool {
        self.index(k).is_some_and(|i| self.bits[i])
    }

    /// Marca a seção; `true` quando ela ainda não estava (fora da grade não entra).
    pub fn insert(&mut self, k: Key) -> bool {
        match self.index(&k) {
            Some(i) if !self.bits[i] => {
                self.bits[i] = true;
                self.keys.push(k);
                true
            }
            _ => false,
        }
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// As seções na ordem em que entraram.
    pub fn keys(&self) -> &[Key] {
        &self.keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insere_uma_vez_e_ignora_fora_da_grade() {
        let mut s = SectionSet::new(10, -3, 2);
        assert!(s.insert((11, 4, -5)));
        assert!(!s.insert((11, 4, -5)));
        assert!(s.contains(&(11, 4, -5)) && !s.contains(&(11, 5, -5)));
        assert!(!s.insert((13, 0, -3)) && !s.insert((10, 16, -3)) && !s.insert((10, -1, -3)));
        assert_eq!(s.len(), 1);
        assert_eq!(s.keys(), &[(11, 4, -5)]);
    }

    #[test]
    fn reset_esvazia_e_troca_a_grade_sem_realocar() {
        let mut s = SectionSet::new(0, 0, 3);
        for k in [(1, 2, 3), (-3, 0, 0), (0, 15, -1)] {
            assert!(s.insert(k));
        }
        let cap = s.bits.capacity();
        s.reset(100, -50, 3);
        assert!(s.is_empty() && s.keys().is_empty());
        assert!(!s.contains(&(1, 2, 3)), "marca antiga não sobra");
        assert!(s.insert((101, 2, -48)) && s.contains(&(101, 2, -48)));
        assert_eq!(s.bits.capacity(), cap, "mesmo tamanho de grade: a memória é a mesma");
        // Grade maior cresce; menor reaproveita.
        s.reset(0, 0, 5);
        assert!(s.insert((5, 0, -5)) && !s.insert((6, 0, 0)));
        s.reset(0, 0, 1);
        assert!(!s.contains(&(5, 0, -5)) && !s.insert((2, 0, 0)) && s.insert((1, 0, -1)));
    }
}
