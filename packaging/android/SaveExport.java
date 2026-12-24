package org.springhill.clannadremake;

import android.content.ContentResolver;
import android.database.Cursor;
import android.net.Uri;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;

import java.io.DataInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/** Publish a locally verified snapshot under a new folder in the selected tree. */
final class SaveExport {
    private SaveExport() {}

    private static Uri create(ContentResolver resolver, Uri parent, String type, String name)
            throws IOException {
        Uri child = DocumentsContract.createDocument(resolver, parent, type, name);
        if (child == null || child.equals(parent)) throw new IOException("Cannot create " + name);
        return child;
    }

    private static String nameOf(ContentResolver resolver, Uri document) throws IOException {
        try (Cursor cursor = resolver.query(document, new String[]{Document.COLUMN_DISPLAY_NAME},
                null, null, null)) {
            if (cursor == null || !cursor.moveToFirst() || cursor.isNull(0))
                throw new IOException("Cannot inspect export");
            return cursor.getString(0);
        }
    }

    private static void copy(ContentResolver resolver, Uri parent, File source,
            byte[] expected, byte[] actual) throws IOException {
        String name = source.getName();
        if (!source.isFile() || !name.matches("(global|read|[0-9]{4})\\.sav|[0-9]{4}\\.bmp"))
            throw new IOException("Unexpected save file");
        Uri file = create(resolver, parent, "application/octet-stream", name);
        if (!name.equals(nameOf(resolver, file))) throw new IOException("File renamed by provider");
        try (InputStream in = new FileInputStream(source);
             OutputStream out = resolver.openOutputStream(file, "w")) {
            if (out == null) throw new IOException("Cannot write save");
            int count;
            while ((count = in.read(expected)) != -1) out.write(expected, 0, count);
        }
        try (InputStream in = new FileInputStream(source);
             InputStream stream = resolver.openInputStream(file)) {
            if (stream == null) throw new IOException("Cannot read back save");
            DataInputStream stored = new DataInputStream(stream);
            int count;
            while ((count = in.read(expected)) != -1) {
                stored.readFully(actual, 0, count);
                for (int i = 0; i < count; i++) {
                    if (actual[i] != expected[i]) throw new IOException("Save data mismatch");
                }
            }
            if (stored.read() != -1) throw new IOException("Unexpected trailing data");
        }
    }

    static String publish(ContentResolver resolver, Uri tree, File local) throws IOException {
        File[] files = local.listFiles();
        File global = new File(local, "global.sav");
        if (files == null || !global.isFile() || !"savedata_zh".equals(local.getName()))
            throw new IOException("Missing local save folder");
        Uri parent = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree));
        Uri folder = create(resolver, parent, Document.MIME_TYPE_DIR, local.getParentFile().getName());
        try {
            String folderName = nameOf(resolver, folder);
            Uri saves = create(resolver, folder, Document.MIME_TYPE_DIR, local.getName());
            if (!local.getName().equals(nameOf(resolver, saves)))
                throw new IOException("Save directory renamed by provider");
            byte[] expected = new byte[32768], actual = new byte[32768];
            // Import requires global.sav. Make it visible only after the other files are complete.
            for (File file : files) {
                if (!file.equals(global)) copy(resolver, saves, file, expected, actual);
            }
            copy(resolver, saves, global, expected, actual);
            return folderName + "/" + local.getName();
        } catch (IOException | RuntimeException failure) {
            try {
                DocumentsContract.deleteDocument(resolver, folder);
            } catch (IOException | RuntimeException cleanup) {
                failure.addSuppressed(cleanup);
            }
            throw failure;
        }
    }
}
