using System.Text.Json;

namespace Tsbe.Gameplay;

public enum NavStatus
{
    Unrequested,
    Pending,
    Ready,
    Failed,
}

/// <summary>Result of asking Rust for a navmesh path.</summary>
public sealed class NavPathResult
{
    public IReadOnlyList<Vec3> Points { get; init; } = Array.Empty<Vec3>();
    public bool HasPath => Points.Count > 0;
    public int Polygons { get; init; }
    public string? Error { get; init; }

    public static NavPathResult Failure(string error) => new() { Error = error };
}

/// <summary>
/// Parses the JSON that <c>tsbe_submit_navmesh_path</c> produces:
/// <c>{"polygons":N,"path":[[x,y,z],...]}</c>, <c>{"polygons":N,"path":null}</c>
/// or <c>{"error":"..."}</c>. Anything else is rejected rather than guessed.
/// </summary>
public static class NavPathJson
{
    public static NavPathResult Parse(string? json)
    {
        if (string.IsNullOrWhiteSpace(json))
        {
            return NavPathResult.Failure("the bridge returned no JSON");
        }

        JsonDocument document;
        try
        {
            document = JsonDocument.Parse(json);
        }
        catch (JsonException error)
        {
            return NavPathResult.Failure($"invalid JSON: {error.Message}");
        }

        using (document)
        {
            var root = document.RootElement;
            if (root.ValueKind != JsonValueKind.Object)
            {
                return NavPathResult.Failure("expected a JSON object");
            }
            if (root.TryGetProperty("error", out var error) &&
                error.ValueKind == JsonValueKind.String)
            {
                return NavPathResult.Failure(error.GetString() ?? "unknown bridge error");
            }

            var polygons = root.TryGetProperty("polygons", out var polygonCount) &&
                           polygonCount.TryGetInt32(out var count)
                ? count
                : 0;

            if (!root.TryGetProperty("path", out var path))
            {
                return NavPathResult.Failure("the result has no path field");
            }
            if (path.ValueKind == JsonValueKind.Null)
            {
                return new NavPathResult { Polygons = polygons };
            }
            if (path.ValueKind != JsonValueKind.Array)
            {
                return NavPathResult.Failure("path is not an array");
            }

            var points = new List<Vec3>();
            foreach (var entry in path.EnumerateArray())
            {
                if (entry.ValueKind != JsonValueKind.Array || entry.GetArrayLength() != 3)
                {
                    return NavPathResult.Failure("a path point is not [x,y,z]");
                }
                var a = entry[0];
                var b = entry[1];
                var c = entry[2];
                if (a.ValueKind != JsonValueKind.Number ||
                    b.ValueKind != JsonValueKind.Number ||
                    c.ValueKind != JsonValueKind.Number)
                {
                    return NavPathResult.Failure("a path coordinate is not a number");
                }
                var point = new Vec3(a.GetSingle(), b.GetSingle(), c.GetSingle());
                if (!point.IsFinite)
                {
                    return NavPathResult.Failure("a path coordinate is not finite");
                }
                points.Add(point);
            }
            return new NavPathResult { Points = points, Polygons = polygons };
        }
    }
}

/// <summary>
/// Walks a path computed by the Rust navmesh. The agent never mirrors the
/// navmesh: it asks for a path, then follows the points at walking speed.
/// </summary>
public sealed class NavAgent
{
    private readonly ITsbeCore _core;
    private readonly string _rows;
    private ulong? _job;

    public NavAgent(ITsbeCore core, string levelRows, float speed = 3.5f)
    {
        _core = core ?? throw new ArgumentNullException(nameof(core));
        _rows = levelRows ?? throw new ArgumentNullException(nameof(levelRows));
        if (!(speed > 0f) || !float.IsFinite(speed))
        {
            throw new ArgumentOutOfRangeException(nameof(speed));
        }
        Speed = speed;
    }

    public float Speed { get; }
    public NavStatus Status { get; private set; }
    public IReadOnlyList<Vec3> Path { get; private set; } = Array.Empty<Vec3>();
    public int NextPoint { get; private set; }
    public string? Error { get; private set; }
    public bool Completed { get; private set; }
    public ulong? Job => _job;

    public bool Request(Vec3 from, Vec3 to)
    {
        if (!from.IsFinite || !to.IsFinite)
        {
            Error = "from and to must be finite";
            Status = NavStatus.Failed;
            return false;
        }
        _job = _core.SubmitNavMeshPath(_rows, from, to);
        Status = NavStatus.Pending;
        Completed = false;
        Error = null;
        Path = Array.Empty<Vec3>();
        NextPoint = 0;
        return true;
    }

    /// <summary>Collects the result when the worker has finished. Non-blocking.</summary>
    public bool Poll()
    {
        if (Status != NavStatus.Pending || _job is not { } job)
        {
            return false;
        }
        var json = _core.TakeJson(job);
        if (json is null)
        {
            return false;
        }

        var result = NavPathJson.Parse(json);
        if (result.Error is not null)
        {
            Status = NavStatus.Failed;
            Error = result.Error;
            _job = null;
            return true;
        }

        Path = result.Points;
        Status = NavStatus.Ready;
        _job = null;
        if (Path.Count < 2)
        {
            Completed = true;
        }
        return true;
    }

    /// <summary>
    /// Moves along the XZ path, keeping the supplied height. Returns the new
    /// position so the caller decides whether to write it back to the entity.
    /// </summary>
    public Vec3 Advance(Vec3 position, float deltaSeconds)
    {
        if (Status != NavStatus.Ready || Completed || Path.Count == 0)
        {
            return position;
        }
        if (!(deltaSeconds > 0f) || !float.IsFinite(deltaSeconds))
        {
            return position;
        }

        var budget = Speed * deltaSeconds;
        while (budget > 0f && NextPoint < Path.Count)
        {
            var target = Path[NextPoint].WithY(position.Y);
            var toTarget = target - position;
            var distance = toTarget.LengthXZ;
            if (distance <= 1e-4f)
            {
                NextPoint++;
                continue;
            }
            if (distance <= budget)
            {
                position = target;
                budget -= distance;
                NextPoint++;
            }
            else
            {
                position += toTarget.NormalizedXZ() * budget;
                budget = 0f;
            }
        }
        if (NextPoint >= Path.Count)
        {
            Completed = true;
        }
        return position;
    }
}
