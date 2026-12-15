package net.minecraft.util;

import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.regex.Pattern;

/** O StringTranslate vanilla da 1.8.9, só para o gerador: o do forgeBin chama o carregador de mods do FML, que não
 *  roda fora do launcher. Lê o en_US.lang do classpath, com o mesmo tratamento de linhas e de formato. */
public class StringTranslate {
    private static final Pattern numericVariablePattern = Pattern.compile("%(\\d+\\$)?[\\d\\.]*[df]");
    private static StringTranslate instance = new StringTranslate();
    private final Map<String, String> languageList = new HashMap<>();

    public StringTranslate() {
        try (BufferedReader r = new BufferedReader(new InputStreamReader(StringTranslate.class.getResourceAsStream("/assets/minecraft/lang/en_US.lang"), StandardCharsets.UTF_8))) {
            for (String s; (s = r.readLine()) != null; ) {
                if (s.isEmpty() || s.charAt(0) == '#') continue;
                int i = s.indexOf('=');
                if (i < 0) continue;
                languageList.put(s.substring(0, i), numericVariablePattern.matcher(s.substring(i + 1)).replaceAll("%$1s"));
            }
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        }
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
