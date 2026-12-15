// Referência numérica do movimento do jogador 1.8.9 em chão plano infinito.
// As contas são as do código decompilado (EntityPlayerSP/EntityPlayer/EntityLivingBase/
// Entity.moveEntity), em Java, com float/double e o MathHelper de tabela do jogo.
// O chão é o topo do bloco y=63 (pés em y=64). Gera mc-client/src/physics/paridade.rs.
// Uso: java scripts/paridade/Paridade.java > mc-client/src/physics/paridade.rs
//      java scripts/paridade/Paridade.java capa > mc-client/src/entities/capa_paridade.rs
// (o modo "capa" soma o chasingPos do EntityPlayer.onUpdate, o cameraYaw do EntityPlayer.onLivingUpdate, o
// distanceWalkedModified do Entity.moveEntity e os giros do LayerCape.doRenderLayer, conferidos no bytecode).
public class Paridade {
    static final float[] SIN_TABLE = new float[65536];
    static { for (int i = 0; i < 65536; ++i) SIN_TABLE[i] = (float)Math.sin((double)i * Math.PI * 2.0D / 65536.0D); }
    static float sin(float f) { return SIN_TABLE[(int)(f * 10430.378F) & 65535]; }
    static float cos(float f) { return SIN_TABLE[(int)(f * 10430.378F + 16384.0F) & 65535]; }

    double posX, posY = 64.0, posZ, motionX, motionY = (0.0D - 0.08D) * 0.9800000190734863D, motionZ;
    float yaw, jumpMovementFactor = 0.02F, flySpeed = 0.05F;
    boolean onGround = true, sprinting, flying, sneak, jump;
    float moveForward, moveStrafe;
    int jumpTicks;
    // Capa: prevPos (Entity.onEntityUpdate), chasingPos (EntityPlayer), cameraYaw e distanceWalkedModified.
    double prevPosX, prevPosY, prevPosZ, chasingPosX, chasingPosY, chasingPosZ, prevChasingPosX, prevChasingPosY, prevChasingPosZ;
    float cameraYaw, prevCameraYaw, distanceWalkedModified, prevDistanceWalkedModified;

    double speed() { double d = 0.10000000149011612D; if (sprinting) d *= 1.0D + 0.30000001192092896D; return d; }

    void moveFlying(float strafe, float forward, float friction) {
        float f = strafe * strafe + forward * forward;
        if (f >= 1.0E-4F) {
            f = (float)Math.sqrt((double)f);
            if (f < 1.0F) f = 1.0F;
            f = friction / f; strafe = strafe * f; forward = forward * f;
            float f1 = sin(yaw * 3.1415927F / 180.0F), f2 = cos(yaw * 3.1415927F / 180.0F);
            motionX += (double)(strafe * f2 - forward * f1);
            motionZ += (double)(forward * f2 + strafe * f1);
        }
    }

    // Caixa do jogador: a posição sai dela (setPosition / resetPositionToBB), como no Entity.
    double minX, minY, minZ, maxX, maxY, maxZ;
    void setPos(double x, double y, double z) {
        posX = x; posY = y; posZ = z;
        float f = 0.6F / 2.0F, f1 = 1.8F;
        minX = x - (double)f; minY = y; minZ = z - (double)f; maxX = x + (double)f; maxY = y + (double)f1; maxZ = z + (double)f;
    }

    void moveEntity(double x, double y, double z) {
        // flag = onGround && isSneaking() && this instanceof EntityPlayer (antes do movimento).
        boolean flag = onGround && sneak;
        double d3x = posX, d3z = posZ;
        double d4 = y;
        if (minY + y < 64.0D && minY >= 64.0D) y = 64.0D - minY; // chão (calculateYOffset)
        minY += y; maxY += y;
        minX += x; maxX += x;
        minZ += z; maxZ += z;
        posX = (minX + maxX) / 2.0D; posY = minY; posZ = (minZ + maxZ) / 2.0D;
        boolean collidedV = d4 != y;
        onGround = collidedV && d4 < 0.0D;
        if (collidedV) motionY = 0.0D;
        // canTriggerWalking() (EntityPlayer: !capabilities.isFlying) && !flag && ridingEntity == null
        if (!flying && !flag) {
            double dx = posX - d3x, dz = posZ - d3z;
            distanceWalkedModified = (float)((double)distanceWalkedModified + (double)(float)Math.sqrt(dx * dx + dz * dz) * 0.6D);
        }
    }

    void moveEntityWithHeading(float strafe, float forward) {
        float f4 = 0.91F;
        if (onGround) f4 = 0.6F * 0.91F;
        float f = 0.16277136F / (f4 * f4 * f4);
        float f5 = onGround ? (float)speed() * f : jumpMovementFactor;
        moveFlying(strafe, forward, f5);
        f4 = 0.91F;
        if (onGround) f4 = 0.6F * 0.91F;
        moveEntity(motionX, motionY, motionZ);
        motionY -= 0.08D;
        motionY *= 0.9800000190734863D;
        motionX *= (double)f4;
        motionZ *= (double)f4;
    }

    void tick(float forward, float strafe) {
        moveForward = forward; moveStrafe = strafe;
        if (sneak) { moveStrafe = (float)((double)moveStrafe * 0.3D); moveForward = (float)((double)moveForward * 0.3D); }
        if (flying) { if (sneak) motionY -= (double)(flySpeed * 3.0F); if (jump) motionY += (double)(flySpeed * 3.0F); }
        if (jumpTicks > 0) --jumpTicks;
        if (Math.abs(motionX) < 0.005D) motionX = 0.0D;
        if (Math.abs(motionY) < 0.005D) motionY = 0.0D;
        if (Math.abs(motionZ) < 0.005D) motionZ = 0.0D;
        if (jump && !flying) {
            if (onGround && jumpTicks == 0) {
                motionY = (double)0.42F;
                if (sprinting) { float f = yaw * 0.017453292F; motionX -= (double)(sin(f) * 0.2F); motionZ += (double)(cos(f) * 0.2F); }
                jumpTicks = 10;
            }
        } else if (!jump) jumpTicks = 0;
        float s = moveStrafe * 0.98F, fw = moveForward * 0.98F;
        if (flying) {
            double d3 = motionY; float f = jumpMovementFactor;
            jumpMovementFactor = flySpeed * (float)(sprinting ? 2 : 1);
            moveEntityWithHeading(s, fw);
            motionY = d3 * 0.6D; jumpMovementFactor = f;
        } else moveEntityWithHeading(s, fw);
        jumpMovementFactor = 0.02F;
        if (sprinting) jumpMovementFactor = (float)((double)jumpMovementFactor + (double)0.02F * 0.3D);
        if (onGround && flying) flying = false;
    }

    // Um tick inteiro do EntityPlayerSP para a capa: Entity.onEntityUpdate (prev*), EntityPlayer.onLivingUpdate
    // (prevCameraYaw, o movimento do tick() e o cameraYaw) e o fim do EntityPlayer.onUpdate (chasingPos).
    void capeTick(float forward) {
        prevPosX = posX; prevPosY = posY; prevPosZ = posZ;
        prevDistanceWalkedModified = distanceWalkedModified;
        prevCameraYaw = cameraYaw;
        tick(forward, 0.0F);
        float f = (float)Math.sqrt(motionX * motionX + motionZ * motionZ);
        if (f > 0.1F) f = 0.1F;
        if (!onGround) f = 0.0F;
        cameraYaw += (f - cameraYaw) * 0.4F;
        prevChasingPosX = chasingPosX; prevChasingPosY = chasingPosY; prevChasingPosZ = chasingPosZ;
        double d5 = posX - chasingPosX, d0 = posY - chasingPosY, d1 = posZ - chasingPosZ, d6 = 10.0D;
        if (d5 > d6) prevChasingPosX = chasingPosX = posX;
        if (d1 > d6) prevChasingPosZ = chasingPosZ = posZ;
        if (d0 > d6) prevChasingPosY = chasingPosY = posY;
        if (d5 < -d6) prevChasingPosX = chasingPosX = posX;
        if (d1 < -d6) prevChasingPosZ = chasingPosZ = posZ;
        if (d0 < -d6) prevChasingPosY = chasingPosY = posY;
        chasingPosX += d5 * 0.25D;
        chasingPosZ += d1 * 0.25D;
        chasingPosY += d0 * 0.25D;
    }

    // LayerCape.doRenderLayer: os três giros [x, z, y] em graus. O corpo (renderYawOffset) fica em 0: yaw 0 e
    // movimento só em +z (e a sobra de float do atan2 cai no índice 0 da tabela de seno).
    float[] capeAngles(float pt) {
        double d0 = prevChasingPosX + (chasingPosX - prevChasingPosX) * (double)pt - (prevPosX + (posX - prevPosX) * (double)pt);
        double d1 = prevChasingPosY + (chasingPosY - prevChasingPosY) * (double)pt - (prevPosY + (posY - prevPosY) * (double)pt);
        double d2 = prevChasingPosZ + (chasingPosZ - prevChasingPosZ) * (double)pt - (prevPosZ + (posZ - prevPosZ) * (double)pt);
        float f = 0.0F;
        double d3 = (double)sin(f * 3.1415927F / 180.0F);
        double d4 = (double)(-cos(f * 3.1415927F / 180.0F));
        float f1 = (float)d1 * 10.0F;
        f1 = f1 < -6.0F ? -6.0F : (f1 > 32.0F ? 32.0F : f1);
        float f2 = (float)(d0 * d3 + d2 * d4) * 100.0F;
        float f3 = (float)(d0 * d4 - d2 * d3) * 100.0F;
        if (f2 < 0.0F) f2 = 0.0F;
        float f4 = prevCameraYaw + (cameraYaw - prevCameraYaw) * pt;
        f1 = f1 + sin((prevDistanceWalkedModified + (distanceWalkedModified - prevDistanceWalkedModified) * pt) * 6.0F) * 32.0F * f4;
        if (sneak) f1 += 25.0F;
        return new float[] { 6.0F + f2 / 2.0F + f1, f3 / 2.0F, -f3 / 2.0F };
    }

    // Tempo parcial das tabelas da capa (meio do tick: exercita a interpolação).
    static final float CAPA_PT = 0.5F;

    // Série da capa: `ticks` ticks com `forward`; em `tpTick` (se >= 0) o S08 põe a posição (e a anterior) em tp.
    static void capeSeries(String name, Paridade p, int ticks, float forward, int tpTick, double[] tp) {
        p.setPos(p.posX, p.posY, p.posZ);
        System.out.print("pub const " + name + ": [[f32; 3]; " + ticks + "] = [");
        for (int i = 0; i < ticks; ++i) {
            if (i == tpTick) { p.setPos(tp[0], tp[1], tp[2]); p.prevPosX = tp[0]; p.prevPosY = tp[1]; p.prevPosZ = tp[2]; }
            p.capeTick(forward);
            float[] a = p.capeAngles(CAPA_PT);
            System.out.print("[" + jf(a[0]) + ", " + jf(a[1]) + ", " + jf(a[2]) + "],");
        }
        System.out.println("];");
    }

    // float do Java como literal f32 do Rust (o toString do float já é o mais curto que volta ao mesmo valor).
    static String jf(float v) { String s = Float.toString(v); return s.contains("E") ? s.replace("E", "e") : s; }

    // Jogador já parado ali há tempo: o chasingPos assentado na posição.
    static Paridade settled(double x, double y, double z) {
        Paridade p = new Paridade();
        p.setPos(x, y, z);
        p.prevPosX = p.chasingPosX = p.prevChasingPosX = x;
        p.prevPosY = p.chasingPosY = p.prevChasingPosY = y;
        p.prevPosZ = p.chasingPosZ = p.prevChasingPosZ = z;
        return p;
    }

    static Paridade flyingAt(double y) { Paridade p = settled(0.0, y, 0.0); p.onGround = false; p.motionY = 0.0D; p.flying = true; return p; }

    static void capa() {
        System.out.println("// GERADO por scripts/paridade/Paridade.java capa (contas do Java 1.8.9). Não editar.");
        System.out.println("// Giros da capa [x, z, y] (graus, LayerCape) por tick no tempo parcial " + CAPA_PT + ", yaw 0, chão em y=64.");
        System.out.println("pub const PT: f32 = " + jf(CAPA_PT) + ";");
        capeSeries("PARADO", settled(0, 64, 0), 20, 0.0F, -1, null);
        Paridade p = settled(0, 64, 0); p.sneak = true; capeSeries("AGACHADO", p, 20, 0.0F, -1, null);
        p = settled(0, 64, 0); p.sneak = true; capeSeries("AGACHADO_ANDANDO", p, 40, 1.0F, -1, null);
        capeSeries("ANDAR", settled(0, 64, 0), 40, 1.0F, -1, null);
        p = settled(0, 64, 0); p.sprinting = true; capeSeries("CORRER", p, 40, 1.0F, -1, null);
        p = flyingAt(70.0); p.sprinting = true; capeSeries("VOAR_CORRENDO", p, 40, 1.0F, -1, null);
        p = flyingAt(70.0); p.jump = true; capeSeries("VOO_SUBIR", p, 20, 0.0F, -1, null);
        p = flyingAt(70.0); p.sneak = true; capeSeries("VOO_DESCER", p, 20, 0.0F, -1, null);
        p = settled(0, 84, 0); p.onGround = false; p.motionY = 0.0D; capeSeries("CAIR", p, 40, 0.0F, -1, null);
        // Teleporte: 30 blocos em x (passa dos 10: o chasing pula, com a sobra de 1/4 do Java) e 4 em z (não pula).
        capeSeries("TELEPORTE", settled(0, 64, 0), 16, 0.0F, 4, new double[] { 30.0, 64.0, 4.0 });
        // Jogador novo (S0C/S07): chasingPos em 0 longe da origem.
        p = new Paridade(); p.setPos(40.0, 64.0, 70.0); p.prevPosX = 40.0; p.prevPosY = 64.0; p.prevPosZ = 70.0;
        capeSeries("NOVO", p, 10, 0.0F, -1, null);
    }
    static void series(String name, Paridade p, int ticks, float forward) {
        p.setPos(p.posX, p.posY, p.posZ);
        System.out.print("pub const " + name + ": [[f64; 3]; " + ticks + "] = [");
        for (int i = 0; i < ticks; ++i) { p.tick(forward, 0.0F); System.out.print("[" + p.posX + ", " + p.posY + ", " + p.posZ + "],"); }
        System.out.println("];");
    }

    public static void main(String[] a) {
        if (a.length > 0 && a[0].equals("capa")) { capa(); return; }
        System.out.println("// GERADO por scripts/paridade/Paridade.java (contas do Java 1.8.9). Não editar.");
        System.out.println("// Posição dos pés por tick, saindo de (0, 64, 0) com yaw 0 no chão plano (topo em y=64).");
        Paridade p = new Paridade(); series("ANDAR", p, 40, 1.0F);
        p = new Paridade(); p.sprinting = true; series("CORRER", p, 40, 1.0F);
        p = new Paridade(); p.sneak = true; series("AGACHAR", p, 40, 1.0F);
        p = new Paridade(); p.jump = true; series("PULAR", p, 12, 0.0F);
        p = new Paridade(); p.jump = true; p.sprinting = true; series("CORRER_PULANDO", p, 40, 1.0F);
        p = new Paridade(); p.onGround = false; p.motionY = 0.0D; p.posY = 64.0 + 20.0; series("CAIR", p, 40, 0.0F);
        p = new Paridade(); p.onGround = false; p.motionY = 0.0D; p.posY = 70.0; p.flying = true; series("VOAR", p, 40, 1.0F);
        p = new Paridade(); p.onGround = false; p.motionY = 0.0D; p.posY = 70.0; p.flying = true; p.sprinting = true; series("VOAR_CORRENDO", p, 40, 1.0F);
        p = new Paridade(); p.onGround = false; p.motionY = 0.0D; p.posY = 66.0; p.flying = true; p.sneak = true; series("VOO_DESCER", p, 20, 0.0F);
        p = new Paridade(); p.onGround = false; p.motionY = 0.0D; p.posY = 70.0; p.flying = true; p.jump = true; series("VOO_SUBIR", p, 20, 0.0F);
    }
}
