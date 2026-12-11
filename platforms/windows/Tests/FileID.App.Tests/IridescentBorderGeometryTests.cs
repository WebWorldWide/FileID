using System.Numerics;
using FileID.Theme.Motion;
using Microsoft.UI.Composition;
using Xunit;

namespace FileID.App.Tests;

public sealed class IridescentBorderGeometryTests
{
    [Fact]
    public void TraceRing_IsFourEdgesAndFourQuarterArcsJoinedClockwise()
    {
        var runs = IridescentRing.Trace(420, 160, 2, 12);

        Assert.Equal(8, runs.Count);
        for (int i = 0; i < runs.Count; i++)
        {
            var next = runs[(i + 1) % runs.Count];
            Assert.True(Vector2.Distance(runs[i].To, next.From) < 1e-3f, $"run {i} does not meet run {i + 1}");
            Assert.Equal(i % 2 == 1, runs[i].ArcRadius > 0);
        }
        Assert.Equal(new Vector2(13, 1), runs[0].From);
        Assert.Equal(new Vector2(407, 1), runs[0].To);
    }

    [Fact]
    public void TraceRing_SamplesTheSweepClockwiseFromThreeOClock()
    {
        var runs = IridescentRing.Trace(182, 182, 2, 0);
        var top = runs[0];

        Assert.All(runs.SelectMany(r => r.Stops), s => Assert.InRange(s.Angle, 0f, 1f));
        Assert.Equal(0.625f, top.Stops[0].Angle, 3);
        Assert.Equal(0.75f, top.Stops[top.Stops.Count / 2].Angle, 3);
        Assert.Equal(0.875f, top.Stops[^1].Angle, 3);
        Assert.Equal(0.125f, runs[1].Stops[^1].Angle, 3);
    }

    [Fact]
    public void TraceRing_StopsAreOrderedAndAtMostSixDipsApartOnASmallRing()
    {
        foreach (var run in IridescentRing.Trace(420, 220, 14, 28))
        {
            var length = run.ArcRadius > 0 ? run.ArcRadius * MathF.PI / 2 : Vector2.Distance(run.From, run.To);
            Assert.True(length / (run.Stops.Count - 1) <= 6f + 1e-3f);
            Assert.Equal(0f, run.Stops[0].Offset, 3);
            Assert.Equal(1f, run.Stops[^1].Offset, 3);
            for (int i = 1; i < run.Stops.Count; i++)
            {
                Assert.True(run.Stops[i].Offset > run.Stops[i - 1].Offset);
            }
        }
    }

    [Fact]
    public void TraceRing_SquareCornersUseSquareCapsAndRoundedOnesOverlapFlat()
    {
        var square = IridescentRing.Trace(100, 50, 2, 0);
        Assert.Equal(4, square.Count);
        Assert.All(square, r => Assert.Equal(CompositionStrokeCap.Square, r.Cap));

        var rounded = IridescentRing.Trace(100, 50, 2, 8);
        Assert.All(rounded, r => Assert.Equal(CompositionStrokeCap.Flat, r.Cap));
        Assert.All(rounded.Where(r => r.ArcRadius == 0), r => Assert.True(r.Overlap > 0));
    }

    [Fact]
    public void TraceRing_ClampsTheRadiusAndSkipsAnEmptyRing()
    {
        var pill = IridescentRing.Trace(100, 40, 2, 500);
        Assert.All(pill.Where(r => r.ArcRadius > 0), r => Assert.Equal(19f, r.ArcRadius, 3));

        Assert.Empty(IridescentRing.Trace(2, 2, 2, 12));
    }
}
