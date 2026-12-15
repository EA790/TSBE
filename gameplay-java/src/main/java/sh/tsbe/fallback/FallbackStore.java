package sh.tsbe.fallback;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.Map;

/**
 * Small key/value store for the fallback editor.
 *
 * <p>Written for the failure modes an Android app actually meets: a kill during
 * save, a full disk, and a file edited by hand. Saves go to a sibling temp file
 * and are renamed over the target, so a crash leaves either the old file or the
 * new one, never half of each. A file that cannot be parsed is moved aside
 * instead of deleted, so the user's work can still be recovered.
 *
 * <p>Values are escaped, so a newline or an '=' in a project name cannot forge
 * a second key.
 */
public final class FallbackStore {
    private static final int MAX_BYTES = 256 * 1024;

    private final Path file;
    private final Map<String, String> values = new LinkedHashMap<>();
    private final Log log;

    public FallbackStore(Path file, Log log) {
        if (file == null) {
            throw new IllegalArgumentException("file is required");
        }
        this.file = file;
        this.log = log;
    }

    public Path file() {
        return file;
    }

    public int size() {
        return values.size();
    }

    public String get(String key, String fallback) {
        if (key == null) {
            return fallback;
        }
        return values.getOrDefault(key, fallback);
    }

    public int getInt(String key, int fallback, int min, int max) {
        var raw = values.get(key);
        if (raw == null) {
            return fallback;
        }
        try {
            var parsed = Integer.parseInt(raw.trim());
            if (parsed < min || parsed > max) {
                log.warn("store", key + "=" + parsed + " is outside " + min + ".." + max + "; using " + fallback);
                return fallback;
            }
            return parsed;
        } catch (NumberFormatException error) {
            log.warn("store", key + " is not a number; using " + fallback);
            return fallback;
        }
    }

    public boolean getBoolean(String key, boolean fallback) {
        var raw = values.get(key);
        if (raw == null) {
            return fallback;
        }
        return switch (raw.trim().toLowerCase(Locale.ROOT)) {
            case "true", "1", "yes", "on" -> true;
            case "false", "0", "no", "off" -> false;
            default -> {
                log.warn("store", key + " is not a boolean; using " + fallback);
                yield fallback;
            }
        };
    }

    public void put(String key, String value) {
        if (key == null || key.isBlank() || key.contains("\n") || key.contains("=")) {
            throw new IllegalArgumentException("invalid key: " + key);
        }
        values.put(key, value == null ? "" : value);
    }

    public void put(String key, int value) {
        put(key, Integer.toString(value));
    }

    public void put(String key, boolean value) {
        put(key, Boolean.toString(value));
    }

    /** Loads the file if it exists. A missing file is normal, not an error. */
    public boolean load() {
        values.clear();
        if (!Files.exists(file)) {
            log.info("store", "no settings file yet: " + file.getFileName());
            return false;
        }
        try {
            var size = Files.size(file);
            if (size > MAX_BYTES) {
                quarantine("settings file is " + size + " bytes");
                return false;
            }
            var lines = Files.readAllLines(file, StandardCharsets.UTF_8);
            for (var line : lines) {
                if (line.isBlank() || line.startsWith("#")) {
                    continue;
                }
                var split = line.indexOf('=');
                if (split <= 0) {
                    log.warn("store", "ignoring malformed line: " + line);
                    continue;
                }
                var key = unescape(line.substring(0, split));
                var value = unescape(line.substring(split + 1));
                if (!key.isBlank()) {
                    values.put(key, value);
                }
            }
            log.info("store", "loaded " + values.size() + " keys from " + file.getFileName());
            return true;
        } catch (IOException error) {
            log.error("store", "cannot read " + file.getFileName() + ": " + error.getMessage());
            quarantine("unreadable: " + error.getMessage());
            return false;
        }
    }

    /**
     * Writes atomically. Returns false when the disk refuses, which the caller
     * shows as an unsaved marker rather than pretending the save worked.
     */
    public boolean save() {
        var temp = file.resolveSibling(file.getFileName() + ".tmp");
        try {
            var parent = file.getParent();
            if (parent != null) {
                Files.createDirectories(parent);
            }
            var text = new StringBuilder();
            text.append("# TSBE fallback settings v1\n");
            for (var entry : values.entrySet()) {
                text.append(escape(entry.getKey())).append('=').append(escape(entry.getValue())).append('\n');
            }
            var bytes = text.toString().getBytes(StandardCharsets.UTF_8);
            if (bytes.length > MAX_BYTES) {
                log.error("store", "refusing to write " + bytes.length + " bytes");
                return false;
            }
            Files.write(temp, bytes);
            try {
                Files.move(temp, file, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
            } catch (AtomicMoveNotSupportedException fallback) {
                log.warn("store", "atomic rename unavailable; using a plain replace");
                Files.move(temp, file, StandardCopyOption.REPLACE_EXISTING);
            }
            log.info("store", "saved " + values.size() + " keys to " + file.getFileName());
            return true;
        } catch (IOException error) {
            log.error("store", "save failed: " + error.getMessage());
            try {
                Files.deleteIfExists(temp);
            } catch (IOException cleanup) {
                log.warn("store", "could not remove " + temp.getFileName() + ": " + cleanup.getMessage());
            }
            return false;
        }
    }

    private void quarantine(String reason) {
        var backup = file.resolveSibling(file.getFileName() + ".corrupt");
        try {
            Files.move(file, backup, StandardCopyOption.REPLACE_EXISTING);
            log.warn("store", reason + "; moved to " + backup.getFileName());
        } catch (IOException error) {
            log.error("store", "could not move the bad file aside: " + error.getMessage());
        }
        values.clear();
    }

    static String escape(String value) {
        var out = new StringBuilder(value.length() + 8);
        for (var i = 0; i < value.length(); i++) {
            var c = value.charAt(i);
            switch (c) {
                case '\\' -> out.append("\\\\");
                case '\n' -> out.append("\\n");
                case '\r' -> out.append("\\r");
                case '=' -> out.append("\\e");
                default -> out.append(c);
            }
        }
        return out.toString();
    }

    static String unescape(String value) {
        var out = new StringBuilder(value.length());
        for (var i = 0; i < value.length(); i++) {
            var c = value.charAt(i);
            if (c != '\\' || i + 1 >= value.length()) {
                out.append(c);
                continue;
            }
            var next = value.charAt(++i);
            switch (next) {
                case 'n' -> out.append('\n');
                case 'r' -> out.append('\r');
                case 'e' -> out.append('=');
                case '\\' -> out.append('\\');
                default -> out.append('\\').append(next);
            }
        }
        return out.toString();
    }
}
