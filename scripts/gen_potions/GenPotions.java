import java.io.*;
import java.util.*;
import net.minecraft.entity.ai.attributes.AttributeModifier;
import net.minecraft.entity.ai.attributes.IAttribute;
import net.minecraft.init.Items;
import net.minecraft.item.ItemPotion;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NBTTagCompound;
import net.minecraft.nbt.NBTTagList;
import net.minecraft.potion.Potion;
import net.minecraft.potion.PotionEffect;
import net.minecraft.potion.PotionHelper;

/** Gera mc-client/src/gen_potions.rs com o código original: os efeitos e o prefixo de cada dano da poção
 *  (PotionHelper.getPotionEffects / getPotionPrefix, o que ItemPotion usa no nome, no brilho e na dica) e os
 *  modificadores de atributo de cada efeito (a parte "Quando bebida" da dica). */
public class GenPotions {
    static String sig(int m) {
        StringBuilder b = new StringBuilder(PotionHelper.getPotionPrefix(m)).append(ItemPotion.isSplash(m) ? "|s" : "|b");
        List<PotionEffect> l = PotionHelper.getPotionEffects(m, false);
        if (l != null) for (PotionEffect e : l) b.append('|').append(e.getPotionID()).append(',').append(e.getDuration()).append(',').append(e.getAmplifier());
        return b.toString();
    }

    static void caso(StringBuilder g, ItemPotion ip, ItemStack st, String cab) {
        g.append(cab).append('\n').append("nome ").append(ip.getItemStackDisplayName(st)).append('\n');
        List<String> tip = new ArrayList<>();
        ip.addInformation(st, null, tip, false);
        for (String t : tip) g.append("dica ").append(t).append('\n');
    }

    public static void main(String[] args) throws Exception {
        // `ItemPotion` exige o Bootstrap; como em scripts/gen_items, só blocos e itens (o resto dele depende do Forge).
        java.lang.reflect.Field reg = net.minecraft.init.Bootstrap.class.getDeclaredField("alreadyRegistered");
        reg.setAccessible(true);
        net.minecraft.block.Block.registerBlocks();
        reg.setBoolean(null, true);
        net.minecraft.item.Item.registerItems();
        String[] s = new String[32768];
        for (int m = 0; m < 32768; m++) s[m] = sig(m);
        // Bits do dano que mudam alguma coisa; a máscara deles tem que reproduzir todos os danos.
        int mask = 0;
        for (int b = 0; b < 15; b++)
            for (int m = 0; m < 32768; m++)
                if (!s[m].equals(s[m ^ (1 << b)])) { mask |= 1 << b; break; }
        for (int m = 0; m < 32768; m++)
            if (!s[m].equals(s[m & mask])) throw new IllegalStateException("máscara 0x" + Integer.toHexString(mask) + " não reproduz o dano " + m);
        List<Integer> bits = new ArrayList<>();
        for (int b = 0; b < 15; b++) if ((mask & 1 << b) != 0) bits.add(b);
        List<String> prefixes = new ArrayList<>();
        for (int m = 0; m < 32768; m++) if (!prefixes.contains(PotionHelper.getPotionPrefix(m))) prefixes.add(PotionHelper.getPotionPrefix(m));

        StringBuilder sb = new StringBuilder();
        sb.append("//! Gerado por scripts/gen_potions/gen.sh com o código original (forgeBin 1.8.9): PotionHelper.getPotionEffects,\n");
        sb.append("//! PotionHelper.getPotionPrefix e Potion.getAttributeModifierMap/getAttributeModifierAmount. Não editar.\n\n");
        sb.append("/// Bits do dano que mudam os efeitos, o prefixo ou o arremesso (os outros não mudam nada).\n");
        sb.append(String.format("pub const POTION_DAMAGE_MASK: u16 = 0x%X;\n\n", mask));
        sb.append("/// `potion.prefix.*` do PotionHelper (nome das poções sem efeito, como \"Poção Estranha\").\n");
        sb.append("pub const PREFIXES: &[&str] = &[");
        for (String p : prefixes) sb.append('"').append(p).append("\", ");
        sb.append("];\n\n");
        sb.append("/// Por índice compacto (os bits de `POTION_DAMAGE_MASK` em ordem, do menor para o maior): o prefixo (em\n");
        sb.append("/// `PREFIXES`) e os efeitos (id, duração em ticks, amplificador), na ordem do `Potion.potionTypes`.\n");
        sb.append("pub const POTION_DAMAGES: &[(u8, &[(u8, i32, u8)])] = &[\n");
        for (int i = 0; i < 1 << bits.size(); i++) {
            int m = 0;
            for (int k = 0; k < bits.size(); k++) if ((i & 1 << k) != 0) m |= 1 << bits.get(k);
            sb.append("    (").append(prefixes.indexOf(PotionHelper.getPotionPrefix(m))).append(", &[");
            List<PotionEffect> l = PotionHelper.getPotionEffects(m, false);
            if (l != null) for (PotionEffect e : l) sb.append(String.format("(%d, %d, %d), ", e.getPotionID(), e.getDuration(), e.getAmplifier()));
            sb.append("]),\n");
        }
        sb.append("];\n\n");
        // Modificadores: o valor de cada nível é linear (nível + 1) em todas as poções; conferido até o nível 255.
        sb.append("/// `Potion.getAttributeModifierMap` de cada efeito: (id, `attribute.name.*`, operação, valor no nível I).\n");
        sb.append("/// O valor no amplificador `a` é `valor * (a + 1)` (`getAttributeModifierAmount`).\n");
        sb.append("pub const POTION_MODIFIERS: &[(u8, &str, u8, f64)] = &[\n");
        for (Potion p : Potion.potionTypes) {
            if (p == null) continue;
            for (Map.Entry<IAttribute, AttributeModifier> e : p.getAttributeModifierMap().entrySet()) {
                double v = p.getAttributeModifierAmount(0, e.getValue());
                for (int a = 0; a < 256; a++)
                    if (Math.abs(p.getAttributeModifierAmount(a, e.getValue()) - v * (a + 1)) > 1e-9) throw new IllegalStateException("não linear: " + p.getName());
                sb.append(String.format(Locale.ROOT, "    (%d, \"%s\", %d, %s),\n", p.getId(), e.getKey().getAttributeUnlocalizedName(), e.getValue().getOperation(), Double.toString(v)));
            }
        }
        sb.append("];\n");
        try (PrintWriter w = new PrintWriter(args[0], "UTF-8")) { w.print(sb); }

        // Referência dos testes: nome e dica de cada dano e de poções com CustomPotionEffects, com as traduções
        // sintéticas do StringTranslate em sombra/ ("[chave]"; padrões só de formato ficam como estão), e as linhas
        // "lang" com essas mesmas traduções. Nenhum texto do jogo vai para o arquivo.
        ItemPotion ip = (ItemPotion) Items.potionitem;
        StringBuilder g = new StringBuilder("# Gerado por scripts/gen_potions/gen.sh: ItemPotion.getItemStackDisplayName e addInformation do\n");
        g.append("# jogo original com traduções sintéticas (\"[chave]\"). \"lang\" = tradução usada; \"dano\"/\"custom\" abrem um caso;\n");
        g.append("# \"nome\" e \"dica\" são a saída.\n");
        for (String[] l : net.minecraft.util.StringTranslate.linhasEnUs())
            if (l[0].startsWith("potion.") || l[0].startsWith("item.potion.") || l[0].startsWith("item.emptyPotion.") || l[0].startsWith("attribute."))
                g.append("lang ").append(l[0]).append('=').append(net.minecraft.util.StringTranslate.sintetico(l[0], l[1])).append('\n');
        for (int i = 0; i < 1 << bits.size(); i++) {
            int m = 0;
            for (int k = 0; k < bits.size(); k++) if ((i & 1 << k) != 0) m |= 1 << bits.get(k);
            caso(g, ip, new ItemStack(ip, 1, m), "dano " + m);
        }
        // (dano, efeitos id:amplificador:duração); lista vazia = CustomPotionEffects presente e vazio.
        // A dica lista os atributos na ordem do HashMultimap (hash da chave e, no mesmo balde, a ordem de entrada):
        // cada par de atributos diferentes nas duas ordens. O mesmo atributo duas vezes sai em ordem aleatória no
        // jogo (HashSet de AttributeModifier com UUID sorteado) e fica de fora.
        String[][] custom = {{"8193", "5:1:1800,1:0:9600"}, {"8226", ""}, {"16389", "6:1:1,19:0:900"}, {"0", "12:0:3600"}, {"8201", "21:4:6000,18:0:40"},
            {"1", "21:0:600,1:0:600"}, {"1", "1:0:600,21:0:600"}, {"1", "5:0:600,21:0:600"}, {"1", "21:0:600,5:0:600"}, {"1", "5:0:600,1:0:600"}, {"1", "1:0:600,5:0:600"},
            {"1", "2:2:32767,18:-1:600,5:127:20"}, {"1", "40:0:600,0:0:600,23:0:600"}};
        for (String[] c : custom) {
            ItemStack st = new ItemStack(ip, 1, Integer.parseInt(c[0]));
            NBTTagList l = new NBTTagList();
            for (String e : c[1].isEmpty() ? new String[0] : c[1].split(",")) {
                String[] f = e.split(":");
                NBTTagCompound t = new NBTTagCompound();
                t.setByte("Id", (byte) Integer.parseInt(f[0]));
                t.setByte("Amplifier", (byte) Integer.parseInt(f[1]));
                t.setInteger("Duration", Integer.parseInt(f[2]));
                l.appendTag(t);
            }
            NBTTagCompound tag = new NBTTagCompound();
            tag.setTag("CustomPotionEffects", l);
            st.setTagCompound(tag);
            caso(g, ip, st, "custom " + c[0] + " " + c[1]);
        }
        try (PrintWriter w = new PrintWriter(args[1], "UTF-8")) { w.print(g); }
        System.out.println("ok máscara 0x" + Integer.toHexString(mask) + ", " + (1 << bits.size()) + " danos -> " + args[0]);
    }
}
