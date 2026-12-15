namespace Tsbe.Gameplay;

/// <summary>
/// Walkability grid. `false` is solid; the border never needs to be walls
/// because the search clamps to the grid, but a caller may still build one.
/// </summary>
public sealed class NavGrid
{
    private readonly bool[] _walkable;

    public NavGrid(int width, int height)
    {
        if (width < 1 || height < 1)
        {
            throw new ArgumentOutOfRangeException(nameof(width), "a grid needs at least one cell");
        }
        Width = width;
        Height = height;
        _walkable = new bool[width * height];
        Array.Fill(_walkable, true);
    }

    public int Width { get; }
    public int Height { get; }
    public int Count => _walkable.Length;

    public bool InBounds(int x, int y) => x >= 0 && y >= 0 && x < Width && y < Height;

    public bool this[int x, int y]
    {
        get => InBounds(x, y) && _walkable[y * Width + x];
        set
        {
            if (!InBounds(x, y))
            {
                throw new ArgumentOutOfRangeException(nameof(x), $"({x},{y}) is outside the grid");
            }
            _walkable[y * Width + x] = value;
        }
    }

    public void SetSolid(int x, int y) => this[x, y] = false;
    public void SetWalkable(int x, int y) => this[x, y] = true;

    public int WalkableCount => _walkable.Count(cell => cell);

    /// <summary>Builds from rows of '.'/'#' as the Rust navmesh tests do.</summary>
    public static Result<NavGrid> FromRows(IReadOnlyList<string> rows)
    {
        if (rows.Count == 0)
        {
            return Result<NavGrid>.Failure("the map has no rows");
        }
        var width = rows[0].Length;
        if (width == 0)
        {
            return Result<NavGrid>.Failure("the map has an empty row");
        }
        if (rows.Any(row => row.Length != width))
        {
            return Result<NavGrid>.Failure("the map must be rectangular");
        }
        var grid = new NavGrid(width, rows.Count);
        for (var y = 0; y < rows.Count; y++)
        {
            for (var x = 0; x < width; x++)
            {
                switch (rows[y][x])
                {
                    case '#':
                        grid.SetSolid(x, y);
                        break;
                    case '.':
                    case ' ':
                        break;
                    default:
                        return Result<NavGrid>.Failure(
                            $"unknown cell '{rows[y][x]}' at {x},{y}");
                }
            }
        }
        return Result<NavGrid>.Success(grid);
    }
}

public readonly record struct GridPoint(int X, int Y)
{
    public int ManhattanTo(GridPoint other) =>
        Math.Abs(X - other.X) + Math.Abs(Y - other.Y);

    public double DistanceTo(GridPoint other)
    {
        var dx = X - other.X;
        var dy = Y - other.Y;
        return Math.Sqrt(dx * dx + dy * dy);
    }
}

public sealed record AStarOptions
{
    public static readonly AStarOptions Default = new();

    /// <summary>Eight-way movement. Diagonal steps cost √2, never 1.</summary>
    public bool Diagonals { get; init; } = true;

    /// <summary>Refuse a corner cut between two solid cells.</summary>
    public bool NoCornerCutting { get; init; } = true;

    /// <summary>Safety valve; a search that hits it is reported, not silently cut.</summary>
    public int MaxExpanded { get; init; } = 200_000;
}

/// <summary>
/// A* over <see cref="NavGrid"/>, written here rather than marshalled to Rust
/// because a chase target can change every tick and a round trip per agent per
/// frame would dominate the budget. The Rust navmesh stays authoritative for
/// baked levels; this handles dynamic local steering.
/// </summary>
public static class Pathfinder
{
    public static Result<IReadOnlyList<GridPoint>> Find(
        NavGrid grid,
        GridPoint start,
        GridPoint goal,
        AStarOptions? options = null)
    {
        ArgumentNullException.ThrowIfNull(grid);
        options ??= AStarOptions.Default;

        if (!grid.InBounds(start.X, start.Y))
        {
            return Result<IReadOnlyList<GridPoint>>.Failure($"start {start} is outside the grid");
        }
        if (!grid.InBounds(goal.X, goal.Y))
        {
            return Result<IReadOnlyList<GridPoint>>.Failure($"goal {goal} is outside the grid");
        }
        if (!grid[start.X, start.Y])
        {
            return Result<IReadOnlyList<GridPoint>>.Failure($"start {start} is solid");
        }
        if (!grid[goal.X, goal.Y])
        {
            return Result<IReadOnlyList<GridPoint>>.Failure($"goal {goal} is solid");
        }
        if (start == goal)
        {
            return Result<IReadOnlyList<GridPoint>>.Success(new[] { start });
        }
        switch (FloodReachable(grid, start, goal, options.MaxExpanded))
        {
            case Reach.Missing:
                return Result<IReadOnlyList<GridPoint>>.Failure("the goal is unreachable");
            case Reach.Exhausted:
                return Result<IReadOnlyList<GridPoint>>.Failure(
                    $"search exceeded {options.MaxExpanded} cells");
            case Reach.Found:
                break;
        }

        var width = grid.Width;
        var size = grid.Count;
        var costs = new float[size];
        var parents = new int[size];
        Array.Fill(costs, float.PositiveInfinity);
        Array.Fill(parents, -1);

        var startIndex = start.Y * width + start.X;
        var goalIndex = goal.Y * width + goal.X;
        costs[startIndex] = 0f;

        var open = new PriorityQueue<int, float>();
        open.Enqueue(startIndex, Heuristic(start, goal, options.Diagonals));
        var closed = new bool[size];
        var expanded = 0;

        while (open.TryDequeue(out var current, out _))
        {
            if (closed[current])
            {
                continue;
            }
            closed[current] = true;
            if (current == goalIndex)
            {
                return Result<IReadOnlyList<GridPoint>>.Success(Rebuild(parents, current, width));
            }
            if (++expanded > options.MaxExpanded)
            {
                return Result<IReadOnlyList<GridPoint>>.Failure(
                    $"search exceeded {options.MaxExpanded} cells");
            }

            var cx = current % width;
            var cy = current / width;
            foreach (var (dx, dy, step) in Steps(options.Diagonals))
            {
                var nx = cx + dx;
                var ny = cy + dy;
                if (!grid.InBounds(nx, ny) || !grid[nx, ny])
                {
                    continue;
                }
                if (dx != 0 && dy != 0 && options.NoCornerCutting &&
                    (!grid[cx + dx, cy] || !grid[cx, cy + dy]))
                {
                    continue;
                }
                var next = ny * width + nx;
                if (closed[next])
                {
                    continue;
                }
                var tentative = costs[current] + step;
                if (tentative >= costs[next])
                {
                    continue;
                }
                costs[next] = tentative;
                parents[next] = current;
                var estimate = tentative + Heuristic(new GridPoint(nx, ny), goal, options.Diagonals);
                open.Enqueue(next, estimate);
            }
        }
        return Result<IReadOnlyList<GridPoint>>.Failure("no route found");
    }

    private enum Reach { Found, Missing, Exhausted }

    private static Reach FloodReachable(NavGrid grid, GridPoint start, GridPoint goal, int limit)
    {
        var seen = new bool[grid.Count];
        var queue = new Queue<GridPoint>();
        queue.Enqueue(start);
        seen[start.Y * grid.Width + start.X] = true;
        var visited = 0;
        while (queue.Count > 0 && visited++ <= limit)
        {
            var cell = queue.Dequeue();
            if (cell == goal)
            {
                return Reach.Found;
            }
            foreach (var (dx, dy, _) in Steps(true))
            {
                var nx = cell.X + dx;
                var ny = cell.Y + dy;
                if (!grid.InBounds(nx, ny) || !grid[nx, ny])
                {
                    continue;
                }
                var index = ny * grid.Width + nx;
                if (seen[index])
                {
                    continue;
                }
                seen[index] = true;
                queue.Enqueue(new GridPoint(nx, ny));
            }
        }
        return queue.Count > 0 ? Reach.Exhausted : Reach.Missing;
    }

    private static float Heuristic(GridPoint from, GridPoint to, bool diagonals)
    {
        var dx = Math.Abs(from.X - to.X);
        var dy = Math.Abs(from.Y - to.Y);
        if (!diagonals)
        {
            return dx + dy;
        }
        // Octile distance: exact for eight-way movement, so A* stays optimal.
        const float root2 = 1.41421356f;
        return MathF.Max(dx, dy) + (root2 - 1f) * MathF.Min(dx, dy);
    }

    private static IReadOnlyList<GridPoint> Rebuild(int[] parents, int current, int width)
    {
        var path = new List<GridPoint>();
        var guard = parents.Length + 1;
        while (current >= 0 && guard-- > 0)
        {
            path.Add(new GridPoint(current % width, current / width));
            current = parents[current];
        }
        path.Reverse();
        return path;
    }

    private static IEnumerable<(int Dx, int Dy, float Cost)> Steps(bool diagonals)
    {
        yield return (0, 1, 1f);
        yield return (0, -1, 1f);
        yield return (1, 0, 1f);
        yield return (-1, 0, 1f);
        if (!diagonals)
        {
            yield break;
        }
        const float root2 = 1.41421356f;
        yield return (1, 1, root2);
        yield return (1, -1, root2);
        yield return (-1, 1, root2);
        yield return (-1, -1, root2);
    }

    /// <summary>Removes collinear points; a straight run becomes one segment.</summary>
    public static IReadOnlyList<GridPoint> Simplify(IReadOnlyList<GridPoint> path)
    {
        ArgumentNullException.ThrowIfNull(path);
        if (path.Count <= 2)
        {
            return path;
        }
        var outPath = new List<GridPoint> { path[0] };
        for (var i = 1; i < path.Count - 1; i++)
        {
            var previous = outPath[^1];
            var current = path[i];
            var next = path[i + 1];
            var straight = (current.X - previous.X) * (next.Y - current.Y) ==
                           (current.Y - previous.Y) * (next.X - current.X);
            if (!straight)
            {
                outPath.Add(current);
            }
        }
        outPath.Add(path[^1]);
        return outPath;
    }
}
