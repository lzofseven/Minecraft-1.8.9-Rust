package net.minecraft.util;

import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.regex.Pattern;

/** Tradutor do gerador das poções, no lugar do StringTranslate do forgeBin (que chama o carregador de mods do FML, que
 *  não roda fora do launcher). Devolve traduções SINTÉTICAS: cada valor com palavras vira "[chave]"; padrões só de
 *  formato ("+%s %s") e valores vazios ficam como estão. Assim a referência dos testes guarda a estrutura do nome e
 *  da dica (ordem, cores, níveis, durações, números) sem nenhum texto do jogo. O en_US.lang do classpath (o jar do
 *  cliente de quem roda o gerador) só serve para saber quais chaves existem e a forma de cada valor. */
public class StringTranslate {
    /** Especificadores de formato do .lang (o StringTranslate troca %d e %f por %s antes do String.format). */
    private static final Pattern numericVariablePattern = Pattern.compile("%(\\d+\\$)?[\\d\\.]*[df]");
    private static final Pattern FORMATO = Pattern.compile("%(\\d+\\$)?[\\d\\.]*[dfs]|%%");
    private static StringTranslate instance = new StringTranslate();
    private final Map<String, String> languageList = new HashMap<>();

    /** "[chave]" no lugar de um valor com palavras; sem palavras (vazio ou só formato), o próprio valor. */
    public static String sintetico(String chave, String valor) {
        return FORMATO.matcher(valor).replaceAll("").codePoints().anyMatch(Character::isLetter) ? "[" + chave + "]" : valor;
    }

    /** Linhas "chave=valor" do en_US.lang do classpath, na ordem do arquivo, como o Locale lê (pula comentário). */
    public static List<String[]> linhasEnUs() {
        List<String[]> out = new ArrayList<>();
        try (BufferedReader r = new BufferedReader(new InputStreamReader(StringTranslate.class.getResourceAsStream("/assets/minecraft/lang/en_US.lang"), StandardCharsets.UTF_8))) {
            for (String s; (s = r.readLine()) != null; ) {
                if (s.isEmpty() || s.charAt(0) == '#') continue;
                int i = s.indexOf('=');
                if (i < 0) continue;
                out.add(new String[] {s.substring(0, i), s.substring(i + 1)});
            }
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        }
        return out;
    }

    public StringTranslate() {
        for (String[] l : linhasEnUs()) languageList.put(l[0], numericVariablePattern.matcher(sintetico(l[0], l[1])).replaceAll("%$1s"));
    }

    static StringTranslate getInstance() { return instance; }
    public synchronized String translateKey(String key) { String s = languageList.get(key); return s == null ? key : s; }
    public synchronized String translateKeyFormat(String key, Object... format) {
        String s = translateKey(key);
        try { return String.format(s, format); } catch (IllegalFormatException e) { return "Format error: " + s; }
    }
    public synchronized boolean isKeyTranslated(String key) { return languageList.containsKey(key); }
    public long getLastUpdateTimeInMilliseconds() { return 0; }
}
