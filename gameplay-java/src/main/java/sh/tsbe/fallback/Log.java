package sh.tsbe.fallback;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * Diagnostics with a bounded ring buffer. Mirrors the C# and Rust logs so one
 * support bundle can be read the same way whichever layer wrote it.
 */
public final class Log {
    public enum Level { DEBUG, INFO, WARN, ERROR }

    public record Entry(long atMillis, Level level, String scope, String message) {
        public String format() {
            return String.format(Locale.ROOT, "%1$tH:%1$tM:%1$tS.%1$tL %2$-5s %3$s: %4$s",
                    atMillis, level, scope, message);
        }
    }

    private final Entry[] entries;
    private int next;
    private int size;

    public Log(int capacity) {
        if (capacity < 1) {
            throw new IllegalArgumentException("capacity must be positive");
        }
        entries = new Entry[capacity];
    }

    public int capacity() {
        return entries.length;
    }

    public int size() {
        return size;
    }

    public void write(Level level, String scope, String message) {
        if (level == null || scope == null || scope.isBlank()) {
            throw new IllegalArgumentException("level and scope are required");
        }
        var entry = new Entry(System.currentTimeMillis(), level, scope,
                message == null ? "" : message.trim());
        entries[next] = entry;
        next = (next + 1) % entries.length;
        if (size < entries.length) {
            size++;
        }
        if (level == Level.ERROR) {
            System.err.println(entry.format());
        }
    }

    public void debug(String scope, String message) {
        write(Level.DEBUG, scope, message);
    }

    public void info(String scope, String message) {
        write(Level.INFO, scope, message);
    }

    public void warn(String scope, String message) {
        write(Level.WARN, scope, message);
    }

    public void error(String scope, String message) {
        write(Level.ERROR, scope, message);
    }

    /** Oldest first. */
    public List<Entry> snapshot() {
        var out = new ArrayList<Entry>(size);
        var start = (next - size + entries.length) % entries.length;
        for (int i = 0; i < size; i++) {
            out.add(entries[(start + i) % entries.length]);
        }
        return out;
    }

    public int count(Level level) {
        var total = 0;
        for (var entry : entries) {
            if (entry != null && entry.level() == level) {
                total++;
            }
        }
        return total;
    }
}
