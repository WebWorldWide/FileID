// A minimal publish/subscribe stream: handlers run synchronously on the publisher's thread, in subscription order, and one throwing handler never starves the rest.

namespace FileID.ViewModels;

internal sealed class EventStream<T>
{
    private readonly object _gate = new();
    private Handler[] _handlers = [];
    private bool _completed;

    public IDisposable Subscribe(Action<T> onNext, Action? onCompleted = null)
    {
        var handler = new Handler(onNext, onCompleted);
        lock (_gate)
        {
            if (!_completed)
            {
                _handlers = [.. _handlers, handler];
                return new Subscription(this, handler);
            }
        }
        onCompleted?.Invoke();
        return Subscription.None;
    }

    /// <summary>Delivers to every handler, then rethrows the first handler exception, if any.</summary>
    public void OnNext(T value)
    {
        Handler[] snapshot;
        lock (_gate)
        {
            if (_completed) return;
            snapshot = _handlers;
        }
        Exception? first = null;
        foreach (var handler in snapshot)
        {
            try { handler.OnNext(value); }
            catch (Exception ex) { first ??= ex; }
        }
        if (first is not null) System.Runtime.ExceptionServices.ExceptionDispatchInfo.Capture(first).Throw();
    }

    public void OnCompleted()
    {
        Handler[] snapshot;
        lock (_gate)
        {
            if (_completed) return;
            _completed = true;
            snapshot = _handlers;
            _handlers = [];
        }
        foreach (var handler in snapshot)
        {
            try { handler.OnCompleted?.Invoke(); }
            catch (Exception) { /* one failing completion handler must not stop the others */ }
        }
    }

    private void Remove(Handler handler)
    {
        lock (_gate) _handlers = _handlers.Where(h => !ReferenceEquals(h, handler)).ToArray();
    }

    private sealed class Handler(Action<T> onNext, Action? onCompleted)
    {
        public Action<T> OnNext { get; } = onNext;
        public Action? OnCompleted { get; } = onCompleted;
    }

    private sealed class Subscription(EventStream<T>? owner, Handler? handler) : IDisposable
    {
        public static readonly Subscription None = new(null, null);

        public void Dispose()
        {
            if (owner is not null && handler is not null) owner.Remove(handler);
        }
    }
}
