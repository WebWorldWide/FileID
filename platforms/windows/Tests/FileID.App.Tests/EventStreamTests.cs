// EventStream is the engine-event fan-out behind EngineClient.Events: synchronous, ordered, unsubscribable, and one bad subscriber never starves the others.

using System;
using System.Collections.Generic;
using FileID.ViewModels;
using Xunit;

namespace FileID.App.Tests;

public class EventStreamTests
{
    [Fact]
    public void DeliversToEverySubscriberInSubscriptionOrder()
    {
        var stream = new EventStream<int>();
        var seen = new List<string>();
        stream.Subscribe(v => seen.Add($"a{v}"));
        stream.Subscribe(v => seen.Add($"b{v}"));

        stream.OnNext(1);
        stream.OnNext(2);

        Assert.Equal(["a1", "b1", "a2", "b2"], seen);
    }

    [Fact]
    public void DisposingOneSubscriptionLeavesAnotherOfTheSameDelegate()
    {
        var stream = new EventStream<int>();
        var count = 0;
        Action<int> handler = _ => count++;
        var first = stream.Subscribe(handler);
        stream.Subscribe(handler);

        first.Dispose();
        stream.OnNext(1);

        Assert.Equal(1, count);
    }

    [Fact]
    public void DisposedSubscriptionStopsReceiving()
    {
        var stream = new EventStream<int>();
        var count = 0;
        var subscription = stream.Subscribe(_ => count++);
        stream.OnNext(1);

        subscription.Dispose();
        subscription.Dispose();
        stream.OnNext(2);

        Assert.Equal(1, count);
    }

    [Fact]
    public void ThrowingSubscriberDoesNotStarveLaterOnesAndTheFirstExceptionSurfaces()
    {
        var stream = new EventStream<int>();
        var later = 0;
        stream.Subscribe(_ => throw new InvalidOperationException("first"));
        stream.Subscribe(_ => throw new InvalidOperationException("second"));
        stream.Subscribe(_ => later++);

        var ex = Assert.Throws<InvalidOperationException>(() => stream.OnNext(1));

        Assert.Equal("first", ex.Message);
        Assert.Equal(1, later);
    }

    [Fact]
    public void SubscriberMayUnsubscribeItselfWhileHandlingAnEvent()
    {
        var stream = new EventStream<int>();
        var other = 0;
        IDisposable? self = null;
        self = stream.Subscribe(_ => self!.Dispose());
        stream.Subscribe(_ => other++);

        stream.OnNext(1);
        stream.OnNext(2);

        Assert.Equal(2, other);
    }

    [Fact]
    public void CompletionNotifiesOnceAndEndsTheStream()
    {
        var stream = new EventStream<int>();
        var received = 0;
        var completed = 0;
        stream.Subscribe(_ => received++, () => completed++);

        stream.OnNext(1);
        stream.OnCompleted();
        stream.OnCompleted();
        stream.OnNext(2);

        Assert.Equal(1, received);
        Assert.Equal(1, completed);
    }

    [Fact]
    public void ThrowingCompletionHandlerDoesNotStopTheOthers()
    {
        var stream = new EventStream<int>();
        var completed = 0;
        stream.Subscribe(_ => { }, () => throw new InvalidOperationException());
        stream.Subscribe(_ => { }, () => completed++);

        stream.OnCompleted();

        Assert.Equal(1, completed);
    }

    [Fact]
    public void SubscribingAfterCompletionCompletesImmediately()
    {
        var stream = new EventStream<int>();
        stream.OnCompleted();
        var completed = 0;
        var received = 0;

        stream.Subscribe(_ => received++, () => completed++).Dispose();
        stream.OnNext(1);

        Assert.Equal(1, completed);
        Assert.Equal(0, received);
    }
}
