//! Substituições de textura para regras MCPatcher/OptiFine simples.

#[derive(Clone, Debug, Default)]
pub struct Rules {
    by_block: std::collections::HashMap<u16, Vec<Rule>>,
}

#[derive(Clone, Debug)]
pub enum Tiles {
    Fixed(u16),
    Top(u16),
    Vertical([u16; 4]),
    Compact([u16; 5]),
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub metadata: u16,
    pub faces: u8,
    pub tiles: Tiles,
}

impl Rules {
    pub fn add(&mut self, block: u16, rule: Rule) {
        self.by_block.entry(block).or_default().push(rule);
    }

    pub fn block(&self, state: u16) -> &[Rule] {
        self.by_block.get(&(state >> 4)).map_or(&[], |rules| rules)
    }

    pub fn is_empty(&self) -> bool {
        self.by_block.is_empty()
    }
}

impl Rule {
    pub fn matches(&self, face: u8, state: u16) -> bool {
        self.faces & (1 << face) != 0 && self.metadata & (1 << (state & 15)) != 0
    }

    pub fn texture(&self, face: u8, state: u16, above: u16, below: u16) -> Option<u16> {
        if !self.matches(face, state) {
            return None;
        }
        match self.tiles {
            Tiles::Fixed(tile) => Some(tile),
            Tiles::Top(tile) => (face >= 2 && above == state).then_some(tile),
            Tiles::Vertical(tiles) if face >= 2 => Some(match (above == state, below == state) {
                (true, false) => tiles[0],
                (true, true) => tiles[1],
                (false, true) => tiles[2],
                (false, false) => tiles[3],
            }),
            Tiles::Vertical(_) | Tiles::Compact(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_uses_caps_only_on_the_matching_legacy_state() {
        let quartz = 155 << 4;
        let pillar = quartz | 2;
        let rule = Rule { metadata: 1 << 2, faces: 0b111100, tiles: Tiles::Vertical([10, 11, 12, 13]) };
        assert_eq!(rule.texture(2, pillar, pillar, 0), Some(10));
        assert_eq!(rule.texture(2, pillar, pillar, pillar), Some(11));
        assert_eq!(rule.texture(2, pillar, quartz, pillar), Some(12));
        assert_eq!(rule.texture(2, pillar, quartz, quartz), Some(13));
        assert_eq!(rule.texture(1, pillar, pillar, pillar), None);
        assert_eq!(rule.texture(2, quartz, quartz, quartz), None);
    }
}
