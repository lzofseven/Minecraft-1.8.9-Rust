#!/bin/bash
# Gera mc-client/src/gen_potions.rs rodando o código original (forgeBin 1.8.9): efeitos e prefixo de cada dano
# da poção e os modificadores de atributo de cada efeito. Também grava mc-client/src/potion/referencia.txt, o nome
# e a dica que o ItemPotion mostra (com traduções sintéticas) para os testes. Uso: scripts/gen_potions/gen.sh
set -e
cd "$(dirname "$0")"
FB=$(ls ~/.gradle/caches/minecraft/net/minecraftforge/forge/1.8.9-*/stable/*/forgeBin-1.8.9-*.jar | head -1)
LIBS=$(find ~/.local/share/PrismLauncher/libraries -name '*.jar' | grep -vE 'minecraft-1.8.9-client|forge-1.8.9|natives' | tr '\n' ':')
# O jar do cliente vai no fim só pelos recursos (o en_US.lang, que o tradutor sintético de sombra/ só usa para saber
# quais chaves existem e quais valores são só formato).
JAR=~/.local/share/PrismLauncher/libraries/com/mojang/minecraft/1.8.9/minecraft-1.8.9-client.jar
# O Guava do 1.8.9 (17.0) na frente: o HashMultimap da dica muda de capacidade (e de ordem) nas versões novas.
GUAVA=~/.local/share/PrismLauncher/libraries/com/google/guava/guava/17.0/guava-17.0.jar
CP="$FB:$GUAVA:$LIBS:$JAR"
OUT=$(mktemp -d)
# O log4j do jogo grava em logs/ na pasta de trabalho.
trap 'rm -rf "$OUT" logs' EXIT
# O StringTranslate do forgeBin chama o FML; o de sombra/ (traduções sintéticas) vem antes dele no classpath.
javac -proc:none -nowarn -d "$OUT" sombra/net/minecraft/util/StringTranslate.java
javac -proc:none -nowarn -XDignore.symbol.file -cp "$OUT:$CP" -d "$OUT" GenPotions.java 2>&1 | grep -v "^Note:" || true
# en_US para o DecimalFormat da dica sair com ponto, como no en_US.lang.
java -Duser.language=en -Duser.country=US -cp "$OUT:$CP" GenPotions ../../mc-client/src/gen_potions.rs ../../mc-client/src/potion/referencia.txt
