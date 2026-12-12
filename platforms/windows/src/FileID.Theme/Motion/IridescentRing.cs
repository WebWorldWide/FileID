using System.Numerics;
using Microsoft.UI.Composition;

namespace FileID.Theme.Motion;

/// <summary>The geometry <see cref="IridescentBorder"/> strokes, kept apart from the control so it can be tested without a XAML runtime.</summary>
internal static class IridescentRing
{
    public readonly record struct SweepStop(float Offset, float Angle);

    public sealed record RingRun(
        Vector2 From, Vector2 To, float Overlap, CompositionStrokeCap Cap,
        Vector2 ArcCenter, float ArcRadius, float ArcTrimOffset, IReadOnlyList<SweepStop> Stops);

    /// <summary>
    /// The stroke's centre line (the bounds inset by half the stroke, corners rounded by <paramref name="radius"/>),
    /// clockwise from the top edge, as four straight runs and four quarter arcs. Each run is painted by a linear
    /// gradient from <see cref="RingRun.From"/> to <see cref="RingRun.To"/> whose stops, at most 6 DIPs apart (or 1/360
    /// of a large ring's perimeter), sample the sweep at <see cref="SweepStop.Angle"/>: the stop's clockwise turn from
    /// 3 o'clock about the centre, in [0, 1). Straight runs reach <see cref="RingRun.Overlap"/> into the arcs so the
    /// joins show no anti-aliased seam; with square corners their square caps fill the corner instead.
    /// </summary>
    public static List<RingRun> Trace(float width, float height, float stroke, float radius)
    {
        var runs = new List<RingRun>();
        float left = stroke / 2, top = stroke / 2;
        float right = Math.Max(width - stroke / 2, left), bottom = Math.Max(height - stroke / 2, top);
        float r = Math.Clamp(radius, 0f, Math.Min(right - left, bottom - top) / 2);
        float perimeter = 2 * (right - left + bottom - top - 4 * r) + 2 * MathF.PI * r;
        if (perimeter <= 0) return runs;
        var center = new Vector2((left + right) / 2, (top + bottom) / 2);
        float step = Math.Max(6f, perimeter / 360f);

        float Turn(Vector2 p)
        {
            float turn = MathF.Atan2(p.Y - center.Y, p.X - center.X) / (2 * MathF.PI);
            return turn < 0 ? turn + 1 : turn;
        }

        void Edge(Vector2 from, Vector2 to)
        {
            float length = Vector2.Distance(from, to);
            if (length <= 0) return;
            int n = (int)MathF.Ceiling(length / step);
            var stops = new SweepStop[n + 1];
            for (int i = 0; i <= n; i++) stops[i] = new SweepStop(i / (float)n, Turn(Vector2.Lerp(from, to, i / (float)n)));
            var cap = r > 0 ? CompositionStrokeCap.Flat : CompositionStrokeCap.Square;
            runs.Add(new RingRun(from, to, r > 0 ? Math.Min(1f, r) : 0f, cap, default, 0f, 0f, stops));
        }

        void Corner(Vector2 c, int quadrant)
        {
            if (r <= 0) return;
            float start = quadrant * MathF.PI / 2;
            var from = c + r * new Vector2(MathF.Cos(start), MathF.Sin(start));
            var to = c + r * new Vector2(MathF.Cos(start + MathF.PI / 2), MathF.Sin(start + MathF.PI / 2));
            var chord = to - from;
            int n = Math.Max(4, (int)MathF.Ceiling(r * MathF.PI / 2 / step));
            var stops = new SweepStop[n + 1];
            for (int i = 0; i <= n; i++)
            {
                float a = start + MathF.PI / 2 * i / n;
                var p = c + r * new Vector2(MathF.Cos(a), MathF.Sin(a));
                stops[i] = new SweepStop(Vector2.Dot(p - from, chord) / chord.LengthSquared(), Turn(p));
            }
            runs.Add(new RingRun(from, to, 0f, CompositionStrokeCap.Flat, c, r, (quadrant + 1) % 4 / 4f, stops));
        }

        Edge(new(left + r, top), new(right - r, top));
        Corner(new(right - r, top + r), 3);
        Edge(new(right, top + r), new(right, bottom - r));
        Corner(new(right - r, bottom - r), 0);
        Edge(new(right - r, bottom), new(left + r, bottom));
        Corner(new(left + r, bottom - r), 1);
        Edge(new(left, bottom - r), new(left, top + r));
        Corner(new(left + r, top + r), 2);
        return runs;
    }
}
