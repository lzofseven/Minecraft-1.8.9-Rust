//! As espécies de pet: cada uma no próprio arquivo, com o modelo de mesmo id em `modelos/`.

mod agua_viva;
mod baiacu;
mod caixa_de_som;
mod caranguejo;
mod disco;
mod dragao;
mod fenix;
mod geleia;
mod pinguim;
mod planetinha;
mod raposa;
mod tatu;
mod totem;

use super::Info;

macro_rules! pets {
    ($(($id:literal, $nome:literal, $desc:literal, $grounded:literal, $wolf:literal, $novo:path)),* $(,)?) => {
        pub const TODOS: &[Info] = &[$(Info { id: $id, nome: $nome, descricao: $desc, grounded: $grounded, follows_wolf: $wolf, novo: $novo }),*];
        pub const NOMES: &[&str] = &[$($nome),*];
        pub const DESCRICOES: &[&str] = &[$($desc),*];
    };
}

// (id do modelo, nome, descrição, anda no chão, segue como lobo, construtor). A ordem é a do seletor e o valor
// gravado em `I:pet` é o índice: pet novo entra no fim.
pets!(
    ("agua_viva_abissal", "Água-viva Abissal", "Nada no ar pulsando o sino, com quatro tentáculos de luz", false, true, agua_viva::novo),
    ("raposa_nove_caudas", "Raposa das Nove Caudas", "Raposa espiritual com nove caudas e fogos-fátuos; senta, dorme enrolada e salta por cima de você", true, true, raposa::novo),
    ("pinguim_patinador", "Pinguim Patinador", "Anda gingando, desliza de barriga para alcançar você e patina em círculos quando fica parado", true, true, pinguim::novo),
    ("caixa_de_som", "Caixa de Som", "Caixa de festa sobre rodas; clique nela para abrir o painel de música do seu Spotify", true, true, caixa_de_som::novo),
    ("tatu_bola", "Tatu-Bola", "Anda farejando, vira bola e rola quando você corre, cava e dorme; clique esquerdo chuta a bola", true, true, tatu::novo),
    ("dragao_celeste", "Dragão Celeste", "Dragão serpente que voa em espiral; faz um looping no pulo, abraça você no agachar duplo e dorme enrolado nos seus pés", false, true, dragao::novo),
    ("fenix_brasa", "Fênix de Brasa", "Voa em oito, pousa no seu ombro quando você para e renasce das cinzas", false, true, fenix::novo),
    ("planetinha", "Planetinha", "Um planeta com anel, duas luas e um satélite; chuva de meteoros no pulo e cidades acesas à noite", false, true, planetinha::novo),
    ("geleia_prisma", "Geleia Prisma", "Geleia que quica mudando de cor; vira panqueca no agachar, dá um superpulo e se divide em mini-geleias", true, true, geleia::novo),
    ("disco_voador", "Disco Voador", "Paira com o anel de luzes girando; raio trator no agachar e dobra espacial no pulo", false, true, disco::novo),
    ("caranguejo_neon", "Caranguejo Ermitão Neon", "Anda de lado com a concha de janelas; se esconde, dança com as pinças e cava tesouros", true, true, caranguejo::novo),
    ("totem_espiritos", "Totem dos Espíritos", "Totem de três rostos que pula atrás de você; roleta dos rostos no pulo e batucada no agachar", true, true, totem::novo),
    ("baiacu_balao", "Baiacu Balão", "Um baiacu preso à sua mão como um balão; infla com espinhos e dá voltas em torno da mão", false, false, baiacu::novo),
);
