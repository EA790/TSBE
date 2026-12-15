namespace Tsbe.Gameplay;

public enum NodeStatus
{
    Success,
    Failure,
    Running,
}

/// <summary>
/// Shared per-agent data. Keys are strings on purpose: a blackboard is authored
/// by designers in the editor, and a typed class per behaviour would turn every
/// new AI idea into a code change.
/// </summary>
public sealed class Blackboard
{
    private readonly Dictionary<string, object?> _values = new(StringComparer.Ordinal);

    public event Action<string, object?>? Changed;

    public void Set(string key, object? value)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(key);
        _values[key] = value;
        Changed?.Invoke(key, value);
    }

    public bool TryGet<T>(string key, out T value)
    {
        if (_values.TryGetValue(key, out var raw) && raw is T typed)
        {
            value = typed;
            return true;
        }
        value = default!;
        return false;
    }

    public T Get<T>(string key, T fallback)
    {
        return TryGet<T>(key, out var value) ? value : fallback;
    }

    public bool Has(string key) => _values.ContainsKey(key);

    public bool Remove(string key) => _values.Remove(key);

    public int Count => _values.Count;
}

/// <summary>A behaviour-tree node. Composite nodes own their children.</summary>
public abstract class BtNode
{
    public abstract NodeStatus Tick(float deltaSeconds, Blackboard blackboard);

    public virtual void Reset() { }

    /// <summary>Stops Running children. Called when a branch is abandoned.</summary>
    public virtual void Abort()
    {
    }
}

public sealed class Sequence : BtNode
{
    private readonly BtNode[] _children;
    private int _running;

    public Sequence(params BtNode[] children)
    {
        if (children.Length == 0)
        {
            throw new ArgumentException("a sequence needs at least one child", nameof(children));
        }
        _children = children;
    }

    public override NodeStatus Tick(float deltaSeconds, Blackboard blackboard)
    {
        for (; _running < _children.Length; _running++)
        {
            var status = _children[_running].Tick(deltaSeconds, blackboard);
            if (status == NodeStatus.Running)
            {
                return NodeStatus.Running;
            }
            if (status == NodeStatus.Failure)
            {
                Reset();
                return NodeStatus.Failure;
            }
        }
        Reset();
        return NodeStatus.Success;
    }

    public override void Reset()
    {
        foreach (var child in _children)
        {
            child.Reset();
        }
        _running = 0;
    }

    public override void Abort()
    {
        foreach (var child in _children)
        {
            child.Abort();
        }
        _running = 0;
    }
}

public sealed class Selector : BtNode
{
    private readonly BtNode[] _children;
    private int _running;

    public Selector(params BtNode[] children)
    {
        if (children.Length == 0)
        {
            throw new ArgumentException("a selector needs at least one child", nameof(children));
        }
        _children = children;
    }

    public override NodeStatus Tick(float deltaSeconds, Blackboard blackboard)
    {
        for (; _running < _children.Length; _running++)
        {
            var status = _children[_running].Tick(deltaSeconds, blackboard);
            if (status == NodeStatus.Running)
            {
                return NodeStatus.Running;
            }
            if (status == NodeStatus.Success)
            {
                Reset();
                return NodeStatus.Success;
            }
        }
        Reset();
        return NodeStatus.Failure;
    }

    public override void Reset()
    {
        foreach (var child in _children)
        {
            child.Reset();
        }
        _running = 0;
    }

    public override void Abort()
    {
        foreach (var child in _children)
        {
            child.Abort();
        }
        _running = 0;
    }
}

public sealed class Condition : BtNode
{
    private readonly Func<Blackboard, bool> _test;

    public Condition(Func<Blackboard, bool> test)
    {
        _test = test ?? throw new ArgumentNullException(nameof(test));
    }

    public override NodeStatus Tick(float deltaSeconds, Blackboard blackboard) =>
        _test(blackboard) ? NodeStatus.Success : NodeStatus.Failure;
}

public sealed class ActionNode : BtNode
{
    private readonly Func<float, Blackboard, NodeStatus> _action;

    public ActionNode(Func<float, Blackboard, NodeStatus> action)
    {
        _action = action ?? throw new ArgumentNullException(nameof(action));
    }

    public override NodeStatus Tick(float deltaSeconds, Blackboard blackboard)
    {
        try
        {
            return _action(deltaSeconds, blackboard);
        }
        catch (Exception error)
        {
            // A script error fails the branch; it must not kill the frame.
            blackboard.Set("last_error", error.Message);
            return NodeStatus.Failure;
        }
    }
}

public sealed class Inverter : BtNode
{
    private readonly BtNode _child;

    public Inverter(BtNode child) => _child = child ?? throw new ArgumentNullException(nameof(child));

    public override NodeStatus Tick(float deltaSeconds, Blackboard blackboard) =>
        _child.Tick(deltaSeconds, blackboard) switch
        {
            NodeStatus.Success => NodeStatus.Failure,
            NodeStatus.Failure => NodeStatus.Success,
            _ => NodeStatus.Running,
        };
}

/// <summary>
/// Runs the child at most once per interval. The timer lives in the node, so
/// every agent that owns one keeps its own schedule.
/// </summary>
public sealed class Cooldown : BtNode
{
    private readonly BtNode _child;
    private readonly float _seconds;
    private float _elapsed;

    public Cooldown(float seconds, BtNode child)
    {
        if (!(seconds > 0f) || !float.IsFinite(seconds))
        {
            throw new ArgumentOutOfRangeException(nameof(seconds));
        }
        _seconds = seconds;
        _child = child ?? throw new ArgumentNullException(nameof(child));
    }

    public override NodeStatus Tick(float deltaSeconds, Blackboard blackboard)
    {
        _elapsed += MathF.Max(0f, deltaSeconds);
        if (_elapsed < _seconds)
        {
            return NodeStatus.Failure;
        }
        var status = _child.Tick(deltaSeconds, blackboard);
        if (status != NodeStatus.Running)
        {
            _elapsed = 0f;
        }
        return status;
    }

    public override void Reset()
    {
        _child.Reset();
        _elapsed = 0f;
    }
}

/// <summary>One scored option in a utility selector.</summary>
public sealed record UtilityOption(string Name, Func<Blackboard, float> Score, BtNode Behaviour);

/// <summary>
/// Picks the highest-scoring option above a threshold. Scores are clamped and
/// a NaN score is treated as zero, so a division by a missing input cannot
/// poison the choice.
/// </summary>
public sealed class UtilitySelector : BtNode
{
    private readonly UtilityOption[] _options;
    private readonly float _threshold;
    private readonly string _chosenKey;
    private int _running = -1;

    public UtilitySelector(string chosenKey, float threshold, params UtilityOption[] options)
    {
        if (options.Length == 0)
        {
            throw new ArgumentException("a utility selector needs options", nameof(options));
        }
        _chosenKey = chosenKey;
        _threshold = threshold;
        _options = options;
    }

    public string? LastChoice { get; private set; }
    public float LastScore { get; private set; }

    public override NodeStatus Tick(float deltaSeconds, Blackboard blackboard)
    {
        if (_running >= 0)
        {
            var status = _options[_running].Behaviour.Tick(deltaSeconds, blackboard);
            if (status == NodeStatus.Running)
            {
                return status;
            }
            _options[_running].Behaviour.Reset();
            _running = -1;
        }

        var best = -1;
        var bestScore = _threshold;
        for (var i = 0; i < _options.Length; i++)
        {
            var raw = _options[i].Score(blackboard);
            var score = float.IsFinite(raw) ? Math.Clamp(raw, 0f, 1f) : 0f;
            if (score > bestScore)
            {
                bestScore = score;
                best = i;
            }
        }
        if (best < 0)
        {
            LastChoice = null;
            LastScore = 0f;
            blackboard.Set(_chosenKey, null);
            return NodeStatus.Failure;
        }

        LastChoice = _options[best].Name;
        LastScore = bestScore;
        blackboard.Set(_chosenKey, LastChoice);
        _running = best;
        var result = _options[best].Behaviour.Tick(deltaSeconds, blackboard);
        if (result != NodeStatus.Running)
        {
            _options[best].Behaviour.Reset();
            _running = -1;
        }
        return result;
    }

    public override void Abort()
    {
        if (_running >= 0)
        {
            _options[_running].Behaviour.Abort();
            _options[_running].Behaviour.Reset();
            _running = -1;
        }
    }
}

/// <summary>
/// One creature: a health pool, an AI tree and a blackboard. Ticking a dead
/// agent is a no-op rather than an error, because a death can land mid-frame.
/// </summary>
public sealed class AiAgent : Behaviour
{
    private readonly Blackboard _board = new();

    public AiAgent(BtNode root, GameLog? log = null)
    {
        Root = root ?? throw new ArgumentNullException(nameof(root));
        Log = log;
    }

    public BtNode Root { get; }
    public Blackboard Board => _board;
    public NodeStatus LastStatus { get; private set; } = NodeStatus.Failure;
    /// <summary>The last script error, kept until the next successful tick.</summary>
    public string? LastError { get; private set; }
    public GameLog? Log { get; }
    public int Ticks { get; private set; }

    protected internal override void OnUpdate(float deltaSeconds)
    {
        if (!float.IsFinite(deltaSeconds) || deltaSeconds <= 0f)
        {
            return;
        }
        Ticks++;
        try
        {
            LastStatus = Root.Tick(deltaSeconds, _board);
            if (_board.TryGet<string>("last_error", out var error))
            {
                LastError = error;
                Log?.Warn("ai", $"{Entity.Name}: {error}");
                _board.Remove("last_error");
            }
            else if (LastStatus != NodeStatus.Failure)
            {
                LastError = null;
            }
        }
        catch (Exception error)
        {
            LastStatus = NodeStatus.Failure;
            LastError = $"{error.GetType().Name}: {error.Message}";
            Log?.Error("ai", $"{Entity.Name}: behaviour tree threw {LastError}");
            Root.Reset();
        }
    }
}
