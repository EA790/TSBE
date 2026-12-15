using System.Collections.Concurrent;

namespace Tsbe.Gameplay;

public enum LogLevel
{
    Debug,
    Info,
    Warn,
    Error,
}

public readonly record struct LogEntry(DateTime At, LogLevel Level, string Scope, string Message)
{
    public override string ToString() =>
        $"{At:HH:mm:ss.fff} {Level.ToString().ToUpperInvariant(),-5} {Scope}: {Message}";
}

/// <summary>
/// Where gameplay diagnostics go. The editor subscribes a sink that forwards to
/// the Rust log; tests subscribe a buffer. Nothing writes to the console
/// directly, so a shipped build cannot spam stdout by accident.
/// </summary>
public interface ILogSink
{
    void Write(LogEntry entry);
}

public sealed class ConsoleLogSink : ILogSink
{
    public void Write(LogEntry entry)
    {
        if (entry.Level == LogLevel.Error)
        {
            Console.Error.WriteLine(entry);
        }
        else
        {
            Console.WriteLine(entry);
        }
    }
}

/// <summary>Bounded in-memory log; the oldest entry is dropped at capacity.</summary>
public sealed class RingLogSink : ILogSink
{
    private readonly ConcurrentQueue<LogEntry> _entries = new();

    public RingLogSink(int capacity = 256)
    {
        if (capacity < 1)
        {
            throw new ArgumentOutOfRangeException(nameof(capacity));
        }
        Capacity = capacity;
    }

    public int Capacity { get; }
    public int Count => _entries.Count;

    public void Write(LogEntry entry)
    {
        _entries.Enqueue(entry);
        while (_entries.Count > Capacity)
        {
            _entries.TryDequeue(out _);
        }
    }

    public IReadOnlyList<LogEntry> Snapshot() => _entries.ToArray();

    public int CountOf(LogLevel level) => _entries.Count(e => e.Level == level);
}

/// <summary>Logging front door. Thread-safe: spawners and AI may run off-thread.</summary>
public sealed class GameLog
{
    private readonly List<ILogSink> _sinks = new();
    private readonly object _gate = new();

    public GameLog(params ILogSink[] sinks)
    {
        foreach (var sink in sinks)
        {
            Add(sink);
        }
    }

    public void Add(ILogSink sink)
    {
        ArgumentNullException.ThrowIfNull(sink);
        lock (_gate)
        {
            _sinks.Add(sink);
        }
    }

    public void Log(LogLevel level, string scope, string message)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(scope);
        // A message from game code is data, not a format string; trimming keeps
        // the log panel readable without hiding its content.
        var entry = new LogEntry(DateTime.UtcNow, level, scope, message.Trim());
        ILogSink[] sinks;
        lock (_gate)
        {
            sinks = _sinks.ToArray();
        }
        foreach (var sink in sinks)
        {
            try
            {
                sink.Write(entry);
            }
            catch (Exception error)
            {
                // A broken sink must not take the frame down with it.
                Console.Error.WriteLine($"log sink {sink.GetType().Name} failed: {error.Message}");
            }
        }
    }

    public void Debug(string scope, string message) => Log(LogLevel.Debug, scope, message);
    public void Info(string scope, string message) => Log(LogLevel.Info, scope, message);
    public void Warn(string scope, string message) => Log(LogLevel.Warn, scope, message);
    public void Error(string scope, string message) => Log(LogLevel.Error, scope, message);
}

/// <summary>Outcome of an operation that can fail for an expected reason.</summary>
public readonly struct Result<T>
{
    private Result(bool ok, T? value, string? error)
    {
        Ok = ok;
        Value = value;
        Error = error;
    }

    public bool Ok { get; }
    public T? Value { get; }
    public string? Error { get; }

    public static Result<T> Success(T value) => new(true, value, null);
    public static Result<T> Failure(string error) => new(false, default, error);

    public T OrElse(T fallback) => Ok && Value is not null ? Value : fallback;

    public TResult Match<TResult>(Func<T, TResult> onOk, Func<string, TResult> onError) =>
        Ok && Value is not null ? onOk(Value) : onError(Error ?? "unknown error");
}
