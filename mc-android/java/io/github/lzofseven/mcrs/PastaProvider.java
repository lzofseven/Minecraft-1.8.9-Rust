package io.github.lzofseven.mcrs;

import android.database.Cursor;
import android.database.MatrixCursor;
import android.os.CancellationSignal;
import android.os.ParcelFileDescriptor;
import android.provider.DocumentsContract.Document;
import android.provider.DocumentsContract.Root;
import android.provider.DocumentsProvider;
import android.webkit.MimeTypeMap;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;

/**
 * Mostra a pasta do jogo (a .minecraft dentro do armazenamento do app) no app Arquivos do sistema, como um "disco" com
 * o nome do app: dá para copiar pacotes de textura para resourcepacks, pegar prints, editar o options.txt. Sem pedir
 * permissão de armazenamento. O ID de cada documento é o caminho do arquivo, sempre conferido contra a pasta base.
 */
public class PastaProvider extends DocumentsProvider {
    /** A autoridade é o pacote do app + este sufixo (o manifesto declara igual), para os APKs instalarem juntos. */
    public static final String SUFIXO = ".pasta";
    public static final String RAIZ = "jogo";

    private static final String[] COLUNAS_RAIZ = {
        Root.COLUMN_ROOT_ID, Root.COLUMN_FLAGS, Root.COLUMN_ICON, Root.COLUMN_TITLE, Root.COLUMN_SUMMARY,
        Root.COLUMN_DOCUMENT_ID, Root.COLUMN_AVAILABLE_BYTES, Root.COLUMN_MIME_TYPES,
    };
    private static final String[] COLUNAS_DOC = {
        Document.COLUMN_DOCUMENT_ID, Document.COLUMN_MIME_TYPE, Document.COLUMN_DISPLAY_NAME,
        Document.COLUMN_LAST_MODIFIED, Document.COLUMN_FLAGS, Document.COLUMN_SIZE,
    };

    private File base;

    @Override
    public boolean onCreate() {
        // HOME do jogo = getFilesDir() (mc-android/src/lib.rs); a pasta é a .minecraft dele.
        base = new File(getContext().getFilesDir(), ".minecraft");
        base.mkdirs();
        return true;
    }

    @Override
    public Cursor queryRoots(String[] projecao) {
        MatrixCursor c = new MatrixCursor(projecao != null ? projecao : COLUNAS_RAIZ);
        MatrixCursor.RowBuilder r = c.newRow();
        r.add(Root.COLUMN_ROOT_ID, RAIZ);
        r.add(Root.COLUMN_FLAGS, Root.FLAG_SUPPORTS_CREATE | Root.FLAG_SUPPORTS_IS_CHILD | Root.FLAG_LOCAL_ONLY);
        r.add(Root.COLUMN_ICON, getContext().getApplicationInfo().icon);
        r.add(Root.COLUMN_TITLE, getContext().getApplicationInfo().loadLabel(getContext().getPackageManager()).toString());
        r.add(Root.COLUMN_SUMMARY, "Pasta do jogo");
        r.add(Root.COLUMN_DOCUMENT_ID, base.getAbsolutePath());
        r.add(Root.COLUMN_AVAILABLE_BYTES, base.getFreeSpace());
        r.add(Root.COLUMN_MIME_TYPES, "*/*");
        return c;
    }

    @Override
    public Cursor queryDocument(String id, String[] projecao) throws FileNotFoundException {
        MatrixCursor c = new MatrixCursor(projecao != null ? projecao : COLUNAS_DOC);
        linha(c, arquivo(id));
        return c;
    }

    @Override
    public Cursor queryChildDocuments(String pai, String[] projecao, String ordem) throws FileNotFoundException {
        MatrixCursor c = new MatrixCursor(projecao != null ? projecao : COLUNAS_DOC);
        File[] filhos = arquivo(pai).listFiles();
        if (filhos != null) {
            for (File f : filhos) {
                linha(c, f);
            }
        }
        return c;
    }

    @Override
    public ParcelFileDescriptor openDocument(String id, String modo, CancellationSignal sinal) throws FileNotFoundException {
        File f = arquivo(id);
        if (f.isDirectory()) {
            throw new FileNotFoundException("é uma pasta: " + id);
        }
        return ParcelFileDescriptor.open(f, ParcelFileDescriptor.parseMode(modo));
    }

    @Override
    public String createDocument(String pai, String tipo, String nome) throws FileNotFoundException {
        File p = arquivo(pai);
        String limpo = nome.replace('/', '_').replace('\0', '_');
        if (limpo.isEmpty() || limpo.equals(".") || limpo.equals("..")) {
            throw new FileNotFoundException("nome inválido");
        }
        File f = new File(p, limpo);
        // Nome já usado: "pacote (1).zip", como o Arquivos faz.
        for (int n = 1; f.exists(); n++) {
            int ponto = limpo.lastIndexOf('.');
            String nomeN = ponto > 0 ? limpo.substring(0, ponto) + " (" + n + ")" + limpo.substring(ponto) : limpo + " (" + n + ")";
            f = new File(p, nomeN);
        }
        try {
            boolean ok = Document.MIME_TYPE_DIR.equals(tipo) ? f.mkdir() : f.createNewFile();
            if (!ok) {
                throw new FileNotFoundException("não criou " + f);
            }
        } catch (IOException e) {
            throw new FileNotFoundException(e.getMessage());
        }
        return f.getAbsolutePath();
    }

    @Override
    public void deleteDocument(String id) throws FileNotFoundException {
        File f = arquivo(id);
        if (f.equals(base)) {
            throw new FileNotFoundException("a pasta do jogo não se apaga por aqui");
        }
        apagar(f);
    }

    @Override
    public String renameDocument(String id, String nome) throws FileNotFoundException {
        File f = arquivo(id);
        String limpo = nome.replace('/', '_').replace('\0', '_');
        File novo = new File(f.getParentFile(), limpo);
        if (f.equals(base) || limpo.isEmpty() || novo.exists() || !f.renameTo(novo)) {
            throw new FileNotFoundException("não renomeou " + id);
        }
        return novo.getAbsolutePath();
    }

    @Override
    public boolean isChildDocument(String pai, String id) {
        try {
            String p = arquivo(pai).getCanonicalPath();
            String f = arquivo(id).getCanonicalPath();
            return f.startsWith(p + "/");
        } catch (IOException e) {
            return false;
        }
    }

    @Override
    public String getDocumentType(String id) throws FileNotFoundException {
        return tipo(arquivo(id));
    }

    /** O arquivo de um ID, recusando o que cair fora da pasta do jogo (../, link para fora). */
    private File arquivo(String id) throws FileNotFoundException {
        File f = new File(id);
        try {
            String b = base.getCanonicalPath();
            String c = f.getCanonicalPath();
            if (!c.equals(b) && !c.startsWith(b + "/")) {
                throw new FileNotFoundException("fora da pasta do jogo: " + id);
            }
        } catch (IOException e) {
            throw new FileNotFoundException(e.getMessage());
        }
        return f;
    }

    private static void apagar(File f) {
        File[] filhos = f.isDirectory() ? f.listFiles() : null;
        if (filhos != null) {
            for (File x : filhos) {
                apagar(x);
            }
        }
        f.delete();
    }

    private static String tipo(File f) {
        if (f.isDirectory()) {
            return Document.MIME_TYPE_DIR;
        }
        String n = f.getName();
        int ponto = n.lastIndexOf('.');
        if (ponto >= 0) {
            String m = MimeTypeMap.getSingleton().getMimeTypeFromExtension(n.substring(ponto + 1).toLowerCase());
            if (m != null) {
                return m;
            }
        }
        return "application/octet-stream";
    }

    private void linha(MatrixCursor c, File f) {
        int flags = 0;
        if (f.canWrite()) {
            flags |= f.isDirectory() ? Document.FLAG_DIR_SUPPORTS_CREATE : Document.FLAG_SUPPORTS_WRITE;
            if (!f.equals(base)) {
                flags |= Document.FLAG_SUPPORTS_DELETE | Document.FLAG_SUPPORTS_RENAME;
            }
        }
        String tipo = tipo(f);
        MatrixCursor.RowBuilder r = c.newRow();
        r.add(Document.COLUMN_DOCUMENT_ID, f.getAbsolutePath());
        r.add(Document.COLUMN_DISPLAY_NAME, f.equals(base) ? "Pasta do jogo" : f.getName());
        r.add(Document.COLUMN_SIZE, f.isDirectory() ? null : f.length());
        r.add(Document.COLUMN_MIME_TYPE, tipo);
        r.add(Document.COLUMN_LAST_MODIFIED, f.lastModified());
        r.add(Document.COLUMN_FLAGS, flags);
    }
}
