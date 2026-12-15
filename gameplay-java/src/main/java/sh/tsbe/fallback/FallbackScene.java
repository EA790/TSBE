package sh.tsbe.fallback;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * Read/write scene used when the Rust core cannot be loaded. It is deliberately
 * small: nodes, transforms and the triangle budget, which is enough to keep the
 * editor usable and to export back to {@code scene.json} once the core is back.
 *
 * <p>It is not a second renderer and never pretends to run gameplay. The
 * inspector shows a "fallback" badge whenever this class owns the document.
 */
public final class FallbackScene {
    /** Canonical triangle counts, matching the Rust mesh primitives. */
    private static final Map<String, Integer> TRIANGLES = Map.of(
            "cube", 12,
            "plane", 2,
            "sphere", 960,
            "cylinder", 96,
            "capsule", 1_088);

    public static final class Node {
        private final int id;
        private String name;
        private final String kind;
        private double x;
        private double y;
        private double z;
        private double yaw;
        private double spin;

        Node(int id, String name, String kind) {
            this.id = id;
            this.name = name;
            this.kind = kind;
        }

        public int id() {
            return id;
        }

        public String name() {
            return name;
        }

        public String kind() {
            return kind;
        }

        public double x() {
            return x;
        }

        public double y() {
            return y;
        }

        public double z() {
            return z;
        }

        public double yaw() {
            return yaw;
        }

        public void setSpin(double radiansPerSecond) {
            this.spin = radiansPerSecond;
        }

        public double[] position() {
            return new double[] {x, y, z};
        }
    }

    private final List<Node> nodes = new ArrayList<>();
    private int nextId = 1;
    private int selected;

    public Node addNode(String kind) {
        var clean = kind == null ? "" : kind.trim().toLowerCase(Locale.ROOT);
        if (!TRIANGLES.containsKey(clean)) {
            throw new IllegalArgumentException("unknown primitive: " + kind);
        }
        var node = new Node(nextId++, clean + " " + nextId, clean);
        nodes.add(node);
        if (selected == 0) {
            selected = node.id;
        }
        return node;
    }

    public Node node(int id) {
        for (var node : nodes) {
            if (node.id == id) {
                return node;
            }
        }
        return null;
    }

    public List<Node> nodes() {
        return List.copyOf(nodes);
    }

    public int count() {
        return nodes.size();
    }

    public int selected() {
        return selected;
    }

    public boolean select(int id) {
        if (node(id) == null) {
            return false;
        }
        selected = id;
        return true;
    }

    public boolean setPosition(int id, double x, double y, double z) {
        var node = node(id);
        if (node == null || !Double.isFinite(x) || !Double.isFinite(y) || !Double.isFinite(z)) {
            return false;
        }
        node.x = x;
        node.y = y;
        node.z = z;
        return true;
    }

    public int triangles() {
        var total = 0;
        for (var node : nodes) {
            total += TRIANGLES.getOrDefault(node.kind, 0);
        }
        return total;
    }

    /** Numeric budget check used by the HUD; 100k triangles per model is the target. */
    public boolean overBudget() {
        return triangles() > 100_000;
    }

    /** One animation step; the fallback preview spins what the user marked. */
    public void step(double deltaSeconds) {
        if (!(deltaSeconds > 0) || !Double.isFinite(deltaSeconds)) {
            return;
        }
        for (var node : nodes) {
            node.yaw = (node.yaw + node.spin * deltaSeconds) % (Math.PI * 2);
        }
    }

    /** Scene document in the same shape the Rust studio exports. */
    public String toJson() {
        var out = new StringBuilder(128);
        out.append("{\"source\":\"java-fallback\",\"nodes\":").append(nodes.size())
                .append(",\"triangles\":").append(triangles())
                .append(",\"selected\":").append(selected)
                .append(",\"items\":[");
        var first = true;
        for (var node : nodes) {
            if (!first) {
                out.append(',');
            }
            first = false;
            out.append(String.format(Locale.ROOT,
                    "{\"id\":%d,\"name\":\"%s\",\"kind\":\"%s\",\"pos\":[%.3f,%.3f,%.3f],\"yaw\":%.4f}",
                    node.id, node.name, node.kind, node.x, node.y, node.z, node.yaw));
        }
        return out.append("]}").toString();
    }

    /** Human-readable summary for the status bar. */
    public String summary() {
        return String.format(Locale.ROOT, "%d nodes, %d tris, selected #%d",
                nodes.size(), triangles(), selected);
    }

    /** Stable key order for the settings/export helper. */
    public Map<String, Integer> triangleTable() {
        return new LinkedHashMap<>(TRIANGLES);
    }
}
