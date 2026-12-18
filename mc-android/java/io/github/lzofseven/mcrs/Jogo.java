package io.github.lzofseven.mcrs;

import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.DocumentsContract;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;

/**
 * A NativeActivity do jogo (o código todo continua no Rust, em libmcclient.so) com o que só dá para fazer em Java:
 * tela cheia de verdade (esconde também a barra de navegação e usa a área do recorte da câmera) e abrir uma pasta
 * do jogo no app Arquivos do sistema, pelo {@link PastaProvider}.
 */
public class Jogo extends NativeActivity {
    @Override
    protected void onCreate(Bundle estado) {
        super.onCreate(estado);
        telaCheia();
    }

    @Override
    protected void onResume() {
        super.onResume();
        telaCheia();
    }

    @Override
    public void onWindowFocusChanged(boolean foco) {
        super.onWindowFocusChanged(foco);
        // A barra volta ao abrir o teclado, a gaveta de notificações ou outro app: esconde de novo ao voltar o foco.
        if (foco) {
            telaCheia();
        }
    }

    /** Modo imersivo: sem barra de status nem de navegação; um gesto na borda mostra as duas por alguns segundos. */
    private void telaCheia() {
        Window w = getWindow();
        // Câmera na tela (furo/entalhe): o jogo desenha também em volta dela, na tela toda. ALWAYS (Android 11+) vale
        // em qualquer borda; SHORT_EDGES (9 e 10) cobre o furo do lado curto, onde ele fica com o celular deitado.
        if (Build.VERSION.SDK_INT >= 28) {
            WindowManager.LayoutParams lp = w.getAttributes();
            int modo = Build.VERSION.SDK_INT >= 30
                    ? WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                    : WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            if (lp.layoutInDisplayCutoutMode != modo) {
                lp.layoutInDisplayCutoutMode = modo;
                w.setAttributes(lp);
            }
        }
        if (Build.VERSION.SDK_INT >= 30) {
            w.setDecorFitsSystemWindows(false);
            WindowInsetsController c = w.getInsetsController();
            if (c != null) {
                c.hide(WindowInsets.Type.systemBars());
                c.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
            }
        } else {
            w.getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                    | View.SYSTEM_UI_FLAG_FULLSCREEN
                    | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                    | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                    | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                    | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN);
        }
    }

    /**
     * Chamado pelo Rust (JNI, de qualquer thread): abre {@code caminho} (uma pasta dentro da do jogo) no app Arquivos.
     * Devolve false quando nenhum app aceitou; aí a pasta ainda aparece no menu lateral do Arquivos.
     */
    public boolean abrirPasta(String caminho) {
        String autoridade = getPackageName() + PastaProvider.SUFIXO;
        Uri pasta = DocumentsContract.buildDocumentUri(autoridade, caminho);
        Uri raiz = DocumentsContract.buildRootUri(autoridade, PastaProvider.RAIZ);
        String[][] tentativas = {
            {pasta.toString(), DocumentsContract.Document.MIME_TYPE_DIR},
            {raiz.toString(), DocumentsContract.Root.MIME_TYPE_ITEM},
        };
        for (String[] t : tentativas) {
            Intent i = new Intent(Intent.ACTION_VIEW);
            i.setDataAndType(Uri.parse(t[0]), t[1]);
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION
                    | Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
            try {
                startActivity(i);
                return true;
            } catch (ActivityNotFoundException | SecurityException e) {
                // tenta a próxima forma
            }
        }
        return false;
    }
}
