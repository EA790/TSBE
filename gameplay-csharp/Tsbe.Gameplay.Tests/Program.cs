using Tsbe.Gameplay;

namespace Tsbe.Gameplay.Tests;

internal static class Check
{
    private static int _passed;
    private static readonly List<string> Failures = new();

    public static void False(string name, bool condition) => True(name, !condition);

    public static void True(string name, bool condition)
    {
        if (condition)
        {
            _passed++;
        }
        else
        {
            Failures.Add(name);
            Console.WriteLine($"  FAIL  {name}");
        }
    }

    public static void Equal<T>(string name, T expected, T actual) =>
        True($"{name} (expected {expected}, got {actual})",
            EqualityComparer<T>.Default.Equals(expected, actual));

    public static void Near(string name, float expected, float actual, float tolerance = 1e-3f) =>
        True($"{name} (expected {expected}, got {actual})", MathF.Abs(expected - actual) <= tolerance);

    public static void Near(string name, double expected, double actual, double tolerance = 1e-9d) =>
        True($"{name} (expected {expected}, got {actual})", Math.Abs(expected - actual) <= tolerance);

    public static void Throws<T>(string name, Action action) where T : Exception
    {
        try
        {
            action();
            True($"{name} (nothing thrown)", false);
        }
        catch (T)
        {
            _passed++;
        }
        catch (Exception error)
        {
            True($"{name} (threw {error.GetType().Name})", false);
        }
    }

    public static int Report()
    {
        Console.WriteLine();
        if (Failures.Count == 0)
        {
            Console.WriteLine($"PASS  {_passed} checks, 0 failures");
            return 0;
        }
        Console.WriteLine($"FAIL  {_passed} passed, {Failures.Count} failed");
        foreach (var failure in Failures)
        {
            Console.WriteLine($"  - {failure}");
        }
        return 1;
    }
}

/// <summary>Deterministic stand-in for the Rust worker. No native library needed.</summary>
internal sealed class FakeCore : ITsbeCore
{
    private readonly Queue<string> _results = new();
    private ulong _next = 1;

    public bool Started { get; private set; }
    public List<(string Rows, Vec3 From, Vec3 To)> Requests { get; } = new();

    public void Start() => Started = true;

    public void Queue(string json) => _results.Enqueue(json);

    public ulong SubmitNavMeshPath(string rows, Vec3 from, Vec3 to)
    {
        Requests.Add((rows, from, to));
        return _next++;
    }

    public string? TakeJson(ulong job) => _results.Count > 0 ? _results.Dequeue() : null;

    public string WaitJson(ulong job) => _results.Count > 0
        ? _results.Dequeue()
        : throw new InvalidOperationException("no queued result");

    public string RunNow(string kind) => "{}";
}

internal static class Program
{
    private static int Main()
    {
        Console.WriteLine("TSBE C# gameplay tests");
        Vectors();
        Entities();
        Player();
        Clock();
        Paths();
        Agent();
        Bridge();
        Grids();
        Stolen();
        Ai();
        Combat();
        Spawning();
        Diagnostics();
        return Check.Report();
    }


    private static void Grids()
    {
        var grid = NavGrid.FromRows(new[] { ".....", ".....", "....." });
        Check.True("open map parses", grid.Ok);
        var map = grid.Value!;
        Check.Equal("width", 5, map.Width);
        Check.Equal("height", 3, map.Height);
        Check.Equal("all walkable", 15, map.WalkableCount);

        var walled = NavGrid.FromRows(new[] { "..#..", "..#..", "....." }).Value!;
        var detour = Pathfinder.Find(walled, new GridPoint(0, 0), new GridPoint(4, 0));
        Check.True("a wall can be walked around", detour.Ok);
        Check.True("the detour is longer than the straight line", detour.Value!.Count > 5);
        Check.True("the goal below the wall is reachable", Pathfinder.Find(walled, new GridPoint(0, 0), new GridPoint(4, 2)).Ok);

        var sealedMap = NavGrid.FromRows(new[] { "..#..", "..#..", "..#.." }).Value!;
        var blocked = Pathfinder.Find(sealedMap, new GridPoint(0, 0), new GridPoint(4, 0));
        Check.False("a sealed half is unreachable", blocked.Ok);

        var open = Pathfinder.Find(map, new GridPoint(0, 0), new GridPoint(4, 0)).Value!;
        Check.Equal("straight path has five cells", 5, open.Count);
        Check.Equal("first cell is the start", new GridPoint(0, 0), open[0]);
        Check.Equal("last cell is the goal", new GridPoint(4, 0), open[^1]);

        var same = Pathfinder.Find(map, new GridPoint(2, 1), new GridPoint(2, 1));
        Check.True("start equals goal", same.Ok);
        Check.Equal("single-cell path", 1, same.Value!.Count);

        var diagonal = Pathfinder.Find(map, new GridPoint(0, 0), new GridPoint(2, 2)).Value!;
        Check.Equal("diagonal path is three cells", 3, diagonal.Count);
        var orthogonal = Pathfinder.Find(map, new GridPoint(0, 0), new GridPoint(2, 2),
            new AStarOptions { Diagonals = false }).Value!;
        Check.Equal("four-way path is five cells", 5, orthogonal.Count);

        var outside = Pathfinder.Find(map, new GridPoint(-1, 0), new GridPoint(2, 2));
        Check.False("outside start refused", outside.Ok);
        Check.True("outside goal refused", !Pathfinder.Find(map, new GridPoint(0, 0), new GridPoint(9, 9)).Ok);

        var solidStart = new NavGrid(4, 4);
        solidStart.SetSolid(0, 0);
        Check.False("solid start refused", Pathfinder.Find(solidStart, new GridPoint(0, 0), new GridPoint(3, 3)).Ok);
        Check.False("solid goal refused", Pathfinder.Find(solidStart, new GridPoint(1, 1), new GridPoint(0, 0)).Ok);

        var corner = NavGrid.FromRows(new[] { ".#", "#." }).Value!;
        var cut = Pathfinder.Find(corner, new GridPoint(0, 0), new GridPoint(1, 1));
        Check.False("corner cutting is refused between two solids", cut.Ok);
        var allowed = Pathfinder.Find(corner, new GridPoint(0, 0), new GridPoint(1, 1),
            new AStarOptions { NoCornerCutting = false });
        Check.True("corner cutting can be enabled", allowed.Ok);

        var tiny = Pathfinder.Find(map, new GridPoint(0, 0), new GridPoint(4, 2),
            new AStarOptions { MaxExpanded = 2 });
        Check.False("the expansion cap is enforced", tiny.Ok);
        Check.True("the cap is named in the error", tiny.Error!.Contains("exceeded"));

        var line = new[] { new GridPoint(0, 0), new GridPoint(1, 0), new GridPoint(2, 0), new GridPoint(3, 0) };
        Check.Equal("collinear points collapse", 2, Pathfinder.Simplify(line).Count);
        var bend = new[] { new GridPoint(0, 0), new GridPoint(1, 0), new GridPoint(1, 1) };
        Check.Equal("a bend is kept", 3, Pathfinder.Simplify(bend).Count);

        Check.True("ragged maps are refused",
            NavGrid.FromRows(new[] { "..", "..." }).Error!.Contains("rectangular"));
        Check.True("unknown cells are refused",
            NavGrid.FromRows(new[] { ".x." }).Error!.Contains("unknown cell"));
        Check.True("empty maps are refused", !NavGrid.FromRows(Array.Empty<string>()).Ok);
        Check.Throws<ArgumentOutOfRangeException>("a zero-size grid is refused", () => new NavGrid(0, 2));
        Check.Throws<ArgumentOutOfRangeException>("writing outside the grid is refused",
            () => map[9, 9] = false);
    }

    private static void Stolen()
    {
        var world = new World();
        var entity = world.Spawn("bear");
        var health = entity.Attach(new Health(40f));
        Check.Equal("component is stored", health, entity.Component<Health>());
        Check.Throws<InvalidOperationException>("a second copy is refused",
            () => entity.Attach(new Health(10f)));
        Check.True("detach works", entity.Detach<Health>());
        Check.True("detached component is gone", entity.Component<Health>() is null);
        entity.Attach(new Health(12f));
        Check.Equal("reattached value is used", 12f, entity.Component<Health>()!.Max);

        var doomed = world.Spawn("gone");
        doomed.Attach(new Health(5f));
        Check.True("destroy", world.Destroy(doomed));
        Check.True("components die with the entity", doomed.Component<Health>() is null);
        Check.Throws<InvalidOperationException>("a dead entity takes no components",
            () => doomed.Attach(new Health(1f)));
    }

    private static void Ai()
    {
        var board = new Blackboard();
        board.Set("hungry", true);
        board.Set("energy", 0.25f);
        Check.True("typed read", board.TryGet<bool>("hungry", out var hungry) && hungry);
        Check.Equal("fallback read", 9, board.Get("missing", 9));
        Check.Equal("wrong type falls back", 9, board.Get("hungry", 9));
        Check.True("remove", board.Remove("hungry") && board.Count == 1);

        var runs = 0;
        var sequence = new Sequence(
            new Condition(b => b.Get("ready", false)),
            new ActionNode((_, _) => { runs++; return NodeStatus.Success; }));
        Check.Equal("a failing condition stops the sequence", NodeStatus.Failure, sequence.Tick(0.1f, board));
        Check.Equal("the action never ran", 0, runs);
        board.Set("ready", true);
        Check.Equal("the sequence succeeds", NodeStatus.Success, sequence.Tick(0.1f, board));
        Check.Equal("the action ran once", 1, runs);

        var selector = new Selector(
            new Condition(_ => false),
            new Condition(_ => true));
        Check.Equal("a selector takes the first success", NodeStatus.Success, selector.Tick(0.1f, board));
        Check.Equal("an inverter flips failure", NodeStatus.Success,
            new Inverter(new Condition(_ => false)).Tick(0.1f, board));

        var ticks = 0;
        var cooldown = new Cooldown(0.5f, new ActionNode((_, _) => { ticks++; return NodeStatus.Success; }));
        cooldown.Tick(0.2f, board);
        cooldown.Tick(0.2f, board);
        Check.Equal("a cooldown holds the child back", 0, ticks);
        cooldown.Tick(0.2f, board);
        Check.Equal("then runs it once", 1, ticks);
        cooldown.Tick(0.1f, board);
        Check.Equal("and restarts the timer", 1, ticks);

        var utility = new UtilitySelector("choice", 0.2f,
            new UtilityOption("flee", _ => 0.9f, new ActionNode((_, _) => NodeStatus.Success)),
            new UtilityOption("eat", _ => 0.3f, new ActionNode((_, _) => NodeStatus.Success)));
        Check.Equal("the best option runs", NodeStatus.Success, utility.Tick(0.1f, board));
        Check.Equal("its name is recorded", "flee", utility.LastChoice);
        Check.Equal("the board sees the choice", "flee", board.Get<string>("choice", ""));
        Check.True("score is reported", MathF.Abs(utility.LastScore - 0.9f) < 1e-5f);

        var nothing = new UtilitySelector("choice", 0.95f,
            new UtilityOption("rest", _ => 0.1f, new ActionNode((_, _) => NodeStatus.Success)));
        Check.Equal("below the threshold nothing is chosen", NodeStatus.Failure, nothing.Tick(0.1f, board));
        Check.True("choice is cleared", nothing.LastChoice is null);

        var nan = new UtilitySelector("choice", 0f,
            new UtilityOption("bad", _ => float.NaN, new ActionNode((_, _) => NodeStatus.Success)),
            new UtilityOption("good", _ => 0.4f, new ActionNode((_, _) => NodeStatus.Success)));
        nan.Tick(0.1f, board);
        Check.Equal("a NaN score never wins", "good", nan.LastChoice);

        var sink = new RingLogSink();
        var log = new GameLog(sink);
        var world = new World();
        var agent = world.Spawn("wolf").Add(new AiAgent(new ActionNode((_, _) => throw new InvalidOperationException("boom")), log));
        world.Update(0.016f);
        Check.Equal("a throwing action fails the branch", NodeStatus.Failure, agent.LastStatus);
        Check.True("the error is kept on the agent", agent.LastError!.Contains("boom"));
        Check.True("and it reached the log", sink.CountOf(LogLevel.Warn) >= 1);

        var throwingRoot = new ActionNode((_, _) => throw new ArgumentException("tree level"));
        var broken = world.Spawn("broken").Add(new AiAgent(throwingRoot));
        world.Update(0.016f);
        Check.Equal("a throwing tree is contained", NodeStatus.Failure, broken.LastStatus);
        Check.Throws<ArgumentException>("a selector needs children", () => new Selector());
        Check.Throws<ArgumentOutOfRangeException>("a zero cooldown is refused", () => new Cooldown(0f, new Condition(_ => true)));
    }

    private static void Combat()
    {
        var log = new GameLog(new RingLogSink());
        var world = new World();
        var hero = world.Spawn("hero");
        hero.Transform = Transform.At(Vec3.Zero);
        var target = world.Spawn("orc");
        target.Transform = Transform.At(new Vec3(1f, 0f, 0f));
        var health = target.Attach(new Health(50f, armour: 0.2f));
        var deaths = 0;
        health.Died += _ => deaths++;
        var system = new CombatSystem(world, log);
        var sword = new Attack("sword", 20f, 2f, Vec3.Zero);

        var hit = system.Strike(hero, target, sword);
        Check.True("an in-range hit lands", hit.Ok);
        Check.Near("armour removes 20 percent", 16f, hit.Value);
        Check.Near("health follows", 34f, health.Current);

        Check.True("healing is capped", health.Heal(1000f) == 16f);
        Check.Near("health is back to full", 50f, health.Current);

        var far = system.Strike(hero, target, new Attack("spear", 10f, 0.5f, new Vec3(10f, 0f, 0f)));
        Check.False("an out-of-range hit is refused", far.Ok);
        Check.True("the reason is distance", far.Error!.Contains("out of range"));

        Check.False("self harm is refused", system.Strike(hero, hero, sword).Ok);
        var armoured = world.Spawn("armoured");
        armoured.Transform = Transform.At(Vec3.Zero);
        Check.False("a target without health is refused", system.Strike(hero, armoured, sword).Ok);
        Check.True("the reason names the missing pool", system.Strike(hero, armoured, sword).Error!.Contains("health"));

        health.ApplyDamage(100f);
        Check.True("the target is dead", health.IsDead);
        Check.Equal("death fires once", 1, deaths);
        Check.Equal("overkill does not fire again", 0f, health.ApplyDamage(5f));
        Check.Equal("healing a dead target does nothing", 0f, health.Heal(5f));
        health.Revive();
        Check.True("revive brings it back", !health.IsDead);
        health.Revive(0.5f);
        Check.Near("revive can be partial", 0.5f, health.Fraction, 1e-4f);

        var victim = world.Spawn("victim");
        victim.Transform = Transform.At(new Vec3(0.5f, 0f, 0f));
        victim.Attach(new Health(5f));
        var kill = system.Strike(hero, victim, sword);
        Check.True("a lethal hit succeeds", kill.Ok);
        Check.True("the victim is destroyed", !victim.Alive);
        Check.Equal("the kill is counted", 1, system.Kills);
        Check.False("a dead attacker cannot strike", system.Strike(victim, hero, sword).Ok);

        Check.Throws<ArgumentOutOfRangeException>("zero maximum health is refused", () => new Health(0f));
        Check.Throws<ArgumentOutOfRangeException>("armour at 1 is refused", () => new Health(10f, 1f));
        Check.Throws<ArgumentOutOfRangeException>("negative armour is refused", () => new Health(10f, -0.1f));
    }

    private static void Spawning()
    {
        var log = new GameLog(new RingLogSink());
        var world = new World();
        var spawner = new Spawner(world, log,
            _ => new ActionNode((_, _) => NodeStatus.Success), maximum: 2);

        var first = spawner.Spawn("grunt", new Vec3(1f, 0f, 0f));
        Check.True("first spawn succeeds", first.Ok);
        Check.Equal("health is attached", 30f, first.Value!.Component<Health>()!.Max);
        Check.True("the agent is attached", first.Value.Get<AiAgent>() is not null);

        Check.True("second spawn succeeds", spawner.Spawn("grunt", new Vec3(2f, 0f, 0f)).Ok);
        var third = spawner.Spawn("grunt", new Vec3(3f, 0f, 0f));
        Check.False("the budget is enforced", third.Ok);
        Check.True("the limit is named", third.Error!.Contains("limit"));
        Check.Equal("one refusal counted", 1, spawner.Refused);
        Check.Equal("two spawned", 2, spawner.Spawned);

        world.Destroy(first.Value!);
        Check.True("a freed slot can be reused", spawner.Spawn("grunt", new Vec3(4f, 0f, 0f)).Ok);
        Check.False("non-finite positions are refused",
            spawner.Spawn("grunt", new Vec3(float.NaN, 0f, 0f)).Ok);

        var brainCalls = 0;
        var counting = new Spawner(new World(), log, _ => { brainCalls++; return new ActionNode((_, _) => NodeStatus.Success); });
        counting.Spawn("a", Vec3.Zero);
        Check.Equal("the brain factory runs once per spawn", 1, brainCalls);
        Check.Throws<ArgumentOutOfRangeException>("a zero budget is refused",
            () => new Spawner(new World(), log, _ => new ActionNode((_, _) => NodeStatus.Success), 0));
    }

    private static void Diagnostics()
    {
        var ring = new RingLogSink(3);
        var log = new GameLog(ring);
        for (var i = 0; i < 5; i++)
        {
            log.Info("test", $"line {i}");
        }
        Check.Equal("the ring is capped", 3, ring.Count);
        Check.Equal("the oldest entries are dropped", "line 4", ring.Snapshot()[^1].Message);
        Check.Equal("levels are counted", 3, ring.CountOf(LogLevel.Info));

        log.Warn("test", "careful");
        log.Error("test", "broken");
        Check.Equal("warn counted", 1, ring.CountOf(LogLevel.Warn));
        Check.Equal("error counted", 1, ring.CountOf(LogLevel.Error));

        var failing = new GameLog(new ThrowingSink(), ring);
        failing.Info("test", "still logged");
        Check.Equal("a broken sink does not stop the others", 1, ring.CountOf(LogLevel.Info));

        var result = Result<int>.Failure("no fuel");
        Check.False("failure is not ok", result.Ok);
        Check.Equal("fallback is used", 7, result.OrElse(7));
        Check.Equal("match routes the error", "no fuel",
            result.Match(_ => "ok", error => error));
        Check.Equal("success carries the value", 5, Result<int>.Success(5).Value);
        Check.Throws<ArgumentOutOfRangeException>("a zero-capacity ring is refused", () => new RingLogSink(0));
        Check.Throws<ArgumentNullException>("a null sink is refused", () => new GameLog((ILogSink)null!));
    }

    private sealed class ThrowingSink : ILogSink
    {
        public void Write(LogEntry entry) => throw new InvalidOperationException("sink offline");
    }

    private static void Vectors()
    {
        var a = new Vec3(1f, 2f, 3f);
        var b = new Vec3(4f, 5f, 6f);
        Check.Equal("add", new Vec3(5f, 7f, 9f), a + b);
        Check.Equal("subtract", new Vec3(-3f, -3f, -3f), a - b);
        Check.Equal("scale", new Vec3(2f, 4f, 6f), a * 2f);
        Check.Equal("divide", a / 2f, new Vec3(0.5f, 1f, 1.5f));
        Check.Equal("zero normalises to zero, not NaN", Vec3.Zero, Vec3.Zero.NormalizedXZ());
        Check.Near("xz length ignores height", 5f, new Vec3(3f, 99f, 4f).LengthXZ);
        Check.Near("xz distance", 5f, new Vec3(0f, 2f, 0f).DistanceXZ(new Vec3(3f, 200f, 4f)));
        var diagonal = new Vec3(1f, 0f, 1f).NormalizedXZ();
        Check.Near("diagonal is unit length", 1f, diagonal.LengthXZ, 1e-5f);
        Check.True("finite check rejects NaN", !new Vec3(float.NaN, 0f, 0f).IsFinite);
        Check.Equal("forward at yaw 0 is +Z", new Vec3(0f, 0f, 1f), Transform.At(Vec3.Zero).Forward);
    }

    private static void Entities()
    {
        var world = new World();
        var first = world.Spawn("player");
        var second = world.Spawn("crate");
        Check.Equal("ids ascend", 1, first.Id);
        Check.Equal("second id", 2, second.Id);
        Check.Equal("count", 2, world.Count);

        var controller = first.Add<PlayerController>();
        Check.True("behaviour is bound to its entity", ReferenceEquals(first, controller.Entity));
        Check.Equal("get finds the script", controller, first.Get<PlayerController>());

        var starts = 0;
        var updates = 0;
        var probe = second.Add<Probe>();
        probe.OnStartHook = () => starts++;
        probe.UpdateHook = () => updates++;
        world.Update(1f / 60f);
        world.Update(1f / 60f);
        Check.Equal("OnStart runs once", 1, starts);
        Check.Equal("OnUpdate runs each tick", 2, updates);

        Check.True("remove", first.Remove<PlayerController>());
        Check.True("get after remove is null", first.Get<PlayerController>() is null);
        Check.True("removing twice is false", !first.Remove<PlayerController>());

        var doomed = world.Spawn("doomed");
        var late = doomed.Add<DestroyItself>();
        world.Update(1f / 60f);
        Check.True("entity destroyed during update is gone", !doomed.Alive);
        Check.True("its behaviour is gone", !late.Alive);
        Check.True("but the other entity survived", second.Alive);
        Check.Equal("count after destroy", 2, world.Count);

        Check.True("destroying a dead entity is false", !world.Destroy(doomed));
        Check.True("find reaches across the world", world.Find<Probe>() is not null);
        Check.Throws<ArgumentOutOfRangeException>("zero delta rejected", () => world.Update(0f));
        Check.Throws<ArgumentOutOfRangeException>("NaN delta rejected", () => world.Update(float.NaN));
    }

    private sealed class Probe : Behaviour
    {
        public Action? OnStartHook { get; set; }
        public Action? UpdateHook { get; set; }
        protected override void OnStart() => OnStartHook?.Invoke();
        protected override void OnUpdate(float deltaSeconds) => UpdateHook?.Invoke();
    }

    private sealed class DestroyItself : Behaviour
    {
        protected override void OnUpdate(float deltaSeconds) => Entity.Destroy();
    }

    private static void Player()
    {
        var world = new World();
        var entity = world.Spawn("player");
        entity.Transform = Transform.At(new Vec3(0f, 2f, 0f));
        var player = entity.Add<PlayerController>();

        player.Tick(1f / 60f);
        Check.True("airborne at first", !player.Grounded);

        var steps = 0;
        while (!player.Grounded && steps < 600)
        {
            player.Tick(1f / 60f);
            steps++;
        }
        Check.True("falls and lands", player.Grounded);
        Check.Near("lands on the ground plane", 0f, entity.Transform.Position.Y, 1e-4f);
        Check.Equal("fall from 2 m takes under 0.8 s", true, steps < 48);

        player.Input = new InputFrame(0f, 0f, true, false);
        player.Tick(1f / 60f);
        Check.True("jump leaves the ground", !player.Grounded);
        Check.True("jump gives upward velocity", player.VerticalVelocity > 0f);
        Check.Near("jump is 4.2 m/s at the start", 4.2f - 9.81f / 60f, player.VerticalVelocity, 1e-3f);

        player.Input = InputFrame.Idle;
        var apex = entity.Transform.Position.Y;
        for (var i = 0; i < 120; i++)
        {
            player.Tick(1f / 60f);
            apex = MathF.Max(apex, entity.Transform.Position.Y);
        }
        Check.True("apex is roughly 0.9 m above the floor", apex > 0.85f && apex < 0.95f);
        Check.True("lands again", player.Grounded);

        var walker = new World().Spawn("walker");
        var walk = walker.Add<PlayerController>();
        walk.Input = new InputFrame(0f, 1f, false, false);
        for (var i = 0; i < 60; i++)
        {
            walk.Tick(1f / 60f);
        }
        Check.Near("one second of walking is 3.2 m", 3.2f, walker.Transform.Position.Z, 0.02f);
        Check.Near("walking faces +Z", 0f, walker.Transform.Yaw, 1e-4f);

        walk.Input = new InputFrame(1f, 0f, false, false);
        for (var i = 0; i < 60; i++)
        {
            walk.Tick(1f / 60f);
        }
        Check.Near("strafing faces +X", MathF.PI / 2f, walker.Transform.Yaw, 1e-3f);

        walk.Input = new InputFrame(1f, 0f, false, true);
        var before = walker.Transform.Position.X;
        for (var i = 0; i < 60; i++)
        {
            walk.Tick(1f / 60f);
        }
        Check.Near("sprint is 1.6x walk", 3.2f * 1.6f, walker.Transform.Position.X - before, 0.05f);

        var clamped = new World().Spawn("clamped");
        var fast = clamped.Add<PlayerController>();
        fast.Input = new InputFrame(8f, 8f, false, false);
        fast.Tick(1f / 60f);
        Check.True("diagonal input never exceeds walk speed",
            clamped.Transform.Position.LengthXZ <= PlayerController.WalkSpeed / 60f + 1e-4f);
        fast.Tick(-1f);
        Check.Near("negative delta is ignored", clamped.Transform.Position.Y, 0f, 1e-5f);
    }

    private static void Clock()
    {
        var clock = new FixedClock(maxCatchUp: 60);
        var steps = 0;
        for (var i = 0; i < 4; i++)
        {
            steps += clock.Advance(0.25d, _ => { });
        }
        Check.Equal("four quarter-second frames are 60 steps", 60, steps);
        Check.Equal("total steps tracked", 60L, clock.TotalSteps);
        Check.Near("no drift is left behind", 0d, clock.Accumulator, 1e-9d);

        var stall = new FixedClock(maxCatchUp: 60);
        Check.Equal("a one-second stall is clamped to 0.25 s", 15, stall.Advance(1d, _ => { }));

        var idle = new FixedClock();
        Check.Equal("a third of a step runs nothing", 0, idle.Advance(0.004d, _ => { }));
        Check.Equal("the remainder is kept", 0, idle.Advance(0.004d, _ => { }));
        Check.Equal("two remainders make a step", 1, idle.Advance(0.009d, _ => { }));
        Check.Near("accumulator keeps a sub-step remainder", 0.000333f, (float)idle.Accumulator, 0.001f);

        var spike = new FixedClock(maxCatchUp: 3);
        Check.Equal("a stall is capped", 3, spike.Advance(5d, _ => { }));
        Check.True("and the backlog is dropped", spike.Accumulator <= (double)FixedClock.Step + 1e-9);

        var jitter = new FixedClock();
        var total = 0;
        for (var i = 0; i < 100; i++)
        {
            total += jitter.Advance(1d / 100d, _ => { });
        }
        Check.True($"jittered frames keep 60 Hz (got {total} steps)", total is 59 or 60);

        Check.Equal("negative elapsed is ignored", 0, new FixedClock().Advance(-1d, _ => { }));
        Check.Throws<ArgumentNullException>("null step rejected",
            () => new FixedClock().Advance(0.1d, null!));
    }

    private static void Paths()
    {
        var good = NavPathJson.Parse("{\"polygons\":4,\"path\":[[0.000,0.000,0.000],[1.500,0.000,2.000]]}");
        Check.Equal("polygon count", 4, good.Polygons);
        Check.Equal("two points", 2, good.Points.Count);
        Check.Near("first x", 0f, good.Points[0].X);
        Check.Near("second z", 2f, good.Points[1].Z);
        Check.True("no error", good.Error is null && good.HasPath);

        var nullPath = NavPathJson.Parse("{\"polygons\":0,\"path\":null}");
        Check.True("null path is a valid empty answer", nullPath.Error is null && !nullPath.HasPath);
        Check.Equal("null path keeps polygon count", 0, nullPath.Polygons);

        var bridgeError = NavPathJson.Parse("{\"error\":\"the level has no walkable cell\"}");
        Check.True("error is surfaced", bridgeError.Error!.Contains("walkable"));

        Check.True("empty text fails", NavPathJson.Parse(" ")!.Error is not null);
        Check.True("bad JSON fails", NavPathJson.Parse("{")!.Error!.Contains("invalid JSON"));
        Check.True("missing path fails", NavPathJson.Parse("{\"polygons\":2}")!.Error!.Contains("path field"));
        Check.True("two coordinates fail", NavPathJson.Parse("{\"path\":[[1,2]]}")!.Error is not null);
        Check.True("text coordinates fail", NavPathJson.Parse("{\"path\":[[1,\"2\",3]]}")!.Error is not null);
        Check.True("NaN fails", NavPathJson.Parse("{\"path\":[[1,NaN,3]]}")!.Error is not null);
        Check.True("an array root fails", NavPathJson.Parse("[]")!.Error is not null);
    }

    private static void Agent()
    {
        const string level = "..#\n..#\n..#";
        var core = new FakeCore();
        var agent = new NavAgent(core, level, speed: 3f);

        Check.True("request succeeds", agent.Request(Vec3.Zero, new Vec3(0f, 0f, 3f)));
        Check.Equal("request is pending", NavStatus.Pending, agent.Status);
        Check.Equal("the bridge saw the level rows", level, core.Requests[0].Rows);
        Check.Near("the bridge saw the destination z", 3f, core.Requests[0].To.Z);
        Check.True("nothing to poll before the worker answers", !agent.Poll());
        core.Queue("{\"polygons\":3,\"path\":[[0,0,0],[0,0,1.5],[0,0,3]]}");
        Check.True("poll returns the completed job", agent.Poll());
        Check.Equal("path is ready", NavStatus.Ready, agent.Status);
        Check.Equal("three points", 3, agent.Path.Count);
        Check.True("job cleared", agent.Job is null);

        var position = Vec3.Zero;
        var ticks = 0;
        for (var i = 0; i < 90 && !agent.Completed; i++)
        {
            position = agent.Advance(position, 1f / 60f);
            ticks++;
        }
        Check.True("agent arrives", agent.Completed);
        Check.Near("agent reaches z = 3", 3f, position.Z, 0.05f);
        Check.Near("agent keeps the supplied height", 0f, position.Y, 1e-4f);
        Check.True($"3 m at 3 m/s takes about a second (took {ticks} ticks)", ticks is >= 60 and <= 62);

        var blocked = new FakeCore();
        blocked.Queue("{\"error\":\"the level has no walkable cell\"}");
        var failing = new NavAgent(blocked, level);
        failing.Request(Vec3.Zero, Vec3.Zero);
        failing.Poll();
        Check.Equal("error status", NavStatus.Failed, failing.Status);
        Check.True("error text is kept", failing.Error!.Contains("walkable"));
        Check.True("a failed agent does not move", failing.Advance(Vec3.Zero, 1f) == Vec3.Zero);

        var detached = new FakeCore();
        detached.Queue("{\"polygons\":1,\"path\":null}");
        var noPath = new NavAgent(detached, level);
        noPath.Request(Vec3.Zero, Vec3.Zero);
        noPath.Poll();
        Check.Equal("no path is not an error", NavStatus.Ready, noPath.Status);
        Check.True("and completes immediately", noPath.Completed);

        var invalid = new NavAgent(new FakeCore(), level);
        Check.True("non-finite target is refused", !invalid.Request(Vec3.Zero, new Vec3(float.NaN, 0f, 0f)));
        Check.Equal("refusal is a failure", NavStatus.Failed, invalid.Status);

        Check.Throws<ArgumentOutOfRangeException>("zero speed rejected",
            () => new NavAgent(new FakeCore(), level, speed: 0f));
        Check.Throws<ArgumentNullException>("null core rejected",
            () => new NavAgent(null!, level));
    }

    private static void Bridge()
    {
        try
        {
            var core = new TsbeNativeCore();
            core.Start();
            Check.True("native worker starts when libtsbe_native is present", true);
            var report = core.RunNow("keys");
            Check.True("native keys command returns JSON", report.StartsWith('[') || report.Contains("error"));
        }
        catch (TsbeCoreUnavailableException error)
        {
            Check.True("missing library is reported as a build hint",
                error.Message.Contains("cargo build -p tsbe-native"));
            Check.True("the hint names LD_LIBRARY_PATH", error.Message.Contains("LD_LIBRARY_PATH"));
        }
    }
}
