// IridescentBorder — a rounded-rectangle stroke painted with a sweep (conic) gradient that turns once every 14 s.
// Stops gold → delight → ai → info → gold, starting at 3 o'clock and running clockwise, as SwiftUI's AngularGradient.
// Frozen to gold under reduced motion; paused while the window is occluded.
//
// Composition has no sweep brush, so each straight run and corner arc of the stroke gets a linear gradient whose
// stops sample the sweep at their angle from the centre, all driven on the compositor by one shared phase.
//
// Usage:
//   <Grid CornerRadius="12">
//       <motion:IridescentBorder StrokeThickness="2" Radius="12" />
//       <ContentControl Content="..." />
//   </Grid>

using System.Numerics;
using Microsoft.UI.Composition;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Hosting;
using Windows.UI;

namespace FileID.Theme.Motion;

public sealed class IridescentBorder : Control
{
    public static readonly DependencyProperty StrokeThicknessProperty =
        DependencyProperty.Register(nameof(StrokeThickness), typeof(double), typeof(IridescentBorder),
            new PropertyMetadata(2.0, OnGeometryChanged));

    /// <summary>
    /// Corner radius of the rendered ring. Named Radius to avoid shadowing
    /// <see cref="Control.CornerRadius"/>, which is a `CornerRadius` struct.
    /// </summary>
    public static readonly DependencyProperty RadiusProperty =
        DependencyProperty.Register(nameof(Radius), typeof(double), typeof(IridescentBorder),
            new PropertyMetadata(12.0, OnGeometryChanged));

    private const float PeriodSeconds = 14f;

    private const string SweepExpression =
        "(Mod(angle - clock.Phase + 1, 1) < 0.25) ? ColorLerpRGB(c0, c1, Mod(angle - clock.Phase + 1, 1) * 4) : " +
        "(Mod(angle - clock.Phase + 1, 1) < 0.5) ? ColorLerpRGB(c1, c2, Mod(angle - clock.Phase + 1, 1) * 4 - 1) : " +
        "(Mod(angle - clock.Phase + 1, 1) < 0.75) ? ColorLerpRGB(c2, c3, Mod(angle - clock.Phase + 1, 1) * 4 - 2) : " +
        "ColorLerpRGB(c3, c0, Mod(angle - clock.Phase + 1, 1) * 4 - 3)";

    private ShapeVisual? _ring;
    private CompositionPropertySet? _clock;
    private bool _paused;

    public IridescentBorder()
    {
        DefaultStyleKey = typeof(IridescentBorder);
        IsHitTestVisible = false;
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
        SizeChanged += (_, _) => Rebuild();
    }

    public double StrokeThickness
    {
        get => (double)GetValue(StrokeThicknessProperty);
        set => SetValue(StrokeThicknessProperty, value);
    }

    public double Radius
    {
        get => (double)GetValue(RadiusProperty);
        set => SetValue(RadiusProperty, value);
    }

    private static void OnGeometryChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
        => ((IridescentBorder)d).Rebuild();

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        if (_ring is not null) return;
        _ring = ElementCompositionPreview.GetElementVisual(this).Compositor.CreateShapeVisual();
        ElementCompositionPreview.SetElementChildVisual(this, _ring);
        ReducedMotion.Instance.PropertyChanged += OnReducedMotionChanged;
        if (XamlRoot is { } root) root.Changed += OnXamlRootChanged;
        Rebuild();
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        ReducedMotion.Instance.PropertyChanged -= OnReducedMotionChanged;
        if (XamlRoot is { } root) root.Changed -= OnXamlRootChanged;
        ElementCompositionPreview.SetElementChildVisual(this, null);
        _ring?.Dispose();
        _ring = null;
        StopClock();
    }

    private void OnReducedMotionChanged(object? sender, System.ComponentModel.PropertyChangedEventArgs e)
        => DispatcherQueue.TryEnqueue(Rebuild);

    private void OnXamlRootChanged(XamlRoot sender, XamlRootChangedEventArgs args) => ApplyPause();

    private void Rebuild()
    {
        if (_ring is null) return;
        var compositor = _ring.Compositor;
        var width = (float)ActualWidth;
        var height = (float)ActualHeight;
        _ring.Size = new Vector2(width, height);
        foreach (var old in _ring.Shapes) old.Dispose();
        _ring.Shapes.Clear();
        if (width <= 0 || height <= 0) return;

        var gold = ResolveColor("GoldColor", Color.FromArgb(0xFF, 0xFF, 0xCC, 0x00));
        ExpressionAnimation? sweep = null;
        if (ReducedMotion.Instance.IsReduced)
        {
            StopClock();
        }
        else
        {
            sweep = compositor.CreateExpressionAnimation(SweepExpression);
            sweep.SetReferenceParameter("clock", EnsureClock(compositor));
            sweep.SetColorParameter("c0", gold);
            sweep.SetColorParameter("c1", ResolveColor("DelightColor", Color.FromArgb(0xFF, 0xF2, 0xA6, 0xC0)));
            sweep.SetColorParameter("c2", ResolveColor("AiColor", Color.FromArgb(0xFF, 0xB1, 0x9B, 0xCE)));
            sweep.SetColorParameter("c3", ResolveColor("InfoColor", Color.FromArgb(0xFF, 0xA0, 0xE2, 0xEA)));
        }

        var stroke = (float)StrokeThickness;
        foreach (var run in IridescentRing.Trace(width, height, stroke, (float)Radius))
        {
            CompositionGeometry geometry;
            if (run.ArcRadius > 0)
            {
                var arc = compositor.CreateEllipseGeometry();
                arc.Center = run.ArcCenter;
                arc.Radius = new Vector2(run.ArcRadius);
                arc.TrimEnd = 0.25f;
                arc.TrimOffset = run.ArcTrimOffset;
                geometry = arc;
            }
            else
            {
                var line = compositor.CreateLineGeometry();
                line.Start = run.From - run.Overlap * Vector2.Normalize(run.To - run.From);
                line.End = run.To + run.Overlap * Vector2.Normalize(run.To - run.From);
                geometry = line;
            }
            var brush = compositor.CreateLinearGradientBrush();
            brush.MappingMode = CompositionMappingMode.Absolute;
            brush.StartPoint = run.From;
            brush.EndPoint = run.To;
            foreach (var stop in run.Stops)
            {
                var colorStop = compositor.CreateColorGradientStop(stop.Offset, gold);
                if (sweep is not null)
                {
                    sweep.SetScalarParameter("angle", stop.Angle);
                    colorStop.StartAnimation("Color", sweep);
                }
                brush.ColorStops.Add(colorStop);
            }
            var shape = compositor.CreateSpriteShape(geometry);
            shape.StrokeBrush = brush;
            shape.StrokeThickness = stroke;
            shape.StrokeStartCap = run.Cap;
            shape.StrokeEndCap = run.Cap;
            _ring.Shapes.Add(shape);
        }
        ApplyPause();
    }

    private CompositionPropertySet EnsureClock(Compositor compositor)
    {
        if (_clock is not null) return _clock;
        _clock = compositor.CreatePropertySet();
        _clock.InsertScalar("Phase", 0f);
        var linear = compositor.CreateLinearEasingFunction();
        var spin = compositor.CreateScalarKeyFrameAnimation();
        spin.InsertKeyFrame(0f, 0f, linear);
        spin.InsertKeyFrame(1f, 1f, linear);
        spin.Duration = TimeSpan.FromSeconds(PeriodSeconds);
        spin.IterationBehavior = AnimationIterationBehavior.Forever;
        _clock.StartAnimation("Phase", spin);
        _paused = false;
        return _clock;
    }

    private void StopClock()
    {
        _clock?.StopAnimation("Phase");
        _clock?.Dispose();
        _clock = null;
        _paused = false;
    }

    private void ApplyPause()
    {
        if (_clock?.TryGetAnimationController("Phase") is not { } controller) return;
        bool hidden = !(XamlRoot?.IsHostVisible ?? true);
        if (hidden == _paused) return;
        if (hidden) controller.Pause();
        else controller.Resume();
        _paused = hidden;
    }

    private static Color ResolveColor(string key, Color fallback)
    {
        if (Application.Current?.Resources[key] is Color c) return c;
        return fallback;
    }
}
