using System;
using System.ComponentModel;
using System.IO;
using System.Numerics;
using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Composition;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Hosting;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.UI;

namespace FileID.Theme.Motion;

/// <summary>One full-window field. The compositor moves soft lights behind the grain and controls.</summary>
public sealed class LavaLampBackground : Grid
{
    private readonly Border _field = new();
    private readonly Image _grain = new() { Stretch = Stretch.Fill, IsHitTestVisible = false };
    private SpriteVisual? _root;
    private XamlRoot? _host;
    private readonly DispatcherTimer _resize = new() { Interval = TimeSpan.FromMilliseconds(120) };
    private readonly record struct Light(float X, float Y, float Width, float Alpha, float Seconds, float Phase, bool Foil);

    private static readonly Light[] LightLayout =
    [
        new(.03f, .90f, .36f, .94f, 27, .18f, false),
        new(.22f, 1.02f, .32f, .76f, 24, .54f, false),
        new(.41f, .02f, .43f, .51f, 35, .17f, false),
        new(.81f, -.02f, .48f, .53f, 30, .50f, true),
        new(.98f, .89f, .45f, .65f, 36, .47f, true),
        new(.14f, .56f, .36f, .39f, 32, .65f, true),
    ];

    public LavaLampBackground()
    {
        IsHitTestVisible = false;
        Children.Add(_field);
        Children.Add(_grain);
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
        SizeChanged += (_, _) =>
        {
            if (_root is null) return;
            _root.Size = new Vector2((float)ActualWidth, (float)ActualHeight);
            _resize.Stop();
            _resize.Start();
        };
        _resize.Tick += (_, _) => { _resize.Stop(); Rebuild(); };
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        if (_root is not null) return;
        _host = XamlRoot;
        if (_host is not null) _host.Changed += HostChanged;
        ReducedMotion.Instance.PropertyChanged += PreferenceChanged;
        TransparencyEffects.Instance.PropertyChanged += PreferenceChanged;
        LavaLampMode.Instance.PropertyChanged += PreferenceChanged;
        var compositor = ElementCompositionPreview.GetElementVisual(_field).Compositor;
        _root = compositor.CreateSpriteVisual();
        _root.Brush = compositor.CreateColorBrush(Color.FromArgb(255, 8, 8, 8));
        _root.Clip = compositor.CreateInsetClip();
        ElementCompositionPreview.SetElementChildVisual(_field, _root);
        Rebuild();
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        _resize.Stop();
        ReducedMotion.Instance.PropertyChanged -= PreferenceChanged;
        TransparencyEffects.Instance.PropertyChanged -= PreferenceChanged;
        LavaLampMode.Instance.PropertyChanged -= PreferenceChanged;
        if (_host is not null) _host.Changed -= HostChanged;
        _host = null;
        ElementCompositionPreview.SetElementChildVisual(_field, null);
        _root?.Children.RemoveAll();
        _root?.Dispose();
        _root = null;
        _grain.Source = null;
    }

    private bool _hidden;
    private void HostChanged(XamlRoot sender, XamlRootChangedEventArgs args)
    {
        if (_hidden == sender.IsHostVisible) Rebuild();
    }

    private void PreferenceChanged(object? sender, PropertyChangedEventArgs args)
        => DispatcherQueue.TryEnqueue(Rebuild);

    private void Rebuild()
    {
        if (_root is not { } root) return;
        root.Children.RemoveAll();
        _hidden = _host?.IsHostVisible == false;
        var mode = LavaLampMode.Instance.Intensity;
        bool solid = TransparencyEffects.Instance.IsSolid;
        root.IsVisible = !solid;
        _grain.Visibility = Visibility.Collapsed;
        root.Size = new Vector2((float)ActualWidth, (float)ActualHeight);
        if (_hidden || solid || mode == LampIntensity.Off || root.Size.X <= 0 || root.Size.Y <= 0) return;

        var calm = mode == LampIntensity.Calm;
        _grain.Source ??= CreateGrain();
        _grain.Opacity = calm ? .53 : 1;
        _grain.Visibility = Visibility.Visible;
        foreach (var light in LightLayout)
        {
            var c = root.Compositor;
            var group = c.CreateContainerVisual();
            float width = Math.Max(325, root.Size.X * light.Width);
            group.Size = new Vector2(width, width * .82f);
            group.CenterPoint = new Vector3(group.Size * .5f, 0);
            group.Opacity = light.Alpha * (calm ? .53f : 1);
            if (light.Foil)
            {
                // Overlapping radial lobes keep foil edges soft without a Win2D blur pass.
                Lobe(group, -.14f, .07f, 255, 232, 138);
                Lobe(group, 0, 0, 175, 243, 214);
                Lobe(group, .13f, -.02f, 197, 229, 255);
                Lobe(group, .26f, .03f, 230, 181, 232);
            }
            else
            {
                Lobe(group, 0, 0, 255, 204, 0);
            }

            group.Offset = new Vector3(root.Size * new Vector2(light.X, light.Y), 0) - group.CenterPoint;
            if (!ReducedMotion.Instance.IsReduced) Animate(group, root.Size.Y, light, calm);
            root.Children.InsertAtTop(group);
        }
    }

    private static void Lobe(ContainerVisual group, float x, float y, byte r, byte g, byte b)
    {
        var c = group.Compositor;
        var v = c.CreateSpriteVisual();
        v.Size = group.Size;
        v.Offset = new Vector3(v.Size * new Vector2(x, y), 0);
        var radial = c.CreateRadialGradientBrush();
        radial.EllipseCenter = radial.EllipseRadius = new Vector2(.5f);
        radial.ColorStops.Add(c.CreateColorGradientStop(0, Color.FromArgb(255, r, g, b)));
        radial.ColorStops.Add(c.CreateColorGradientStop(.34f, Color.FromArgb(215, r, g, b)));
        radial.ColorStops.Add(c.CreateColorGradientStop(.76f, Color.FromArgb(45, r, g, b)));
        radial.ColorStops.Add(c.CreateColorGradientStop(1, Color.FromArgb(0, r, g, b)));
        v.Brush = radial;
        group.Children.InsertAtTop(v);
    }

    private static void Animate(ContainerVisual v, float height, Light light, bool calm)
    {
        var c = v.Compositor;
        var move = c.CreateVector3KeyFrameAnimation();
        var stretch = c.CreateVector3KeyFrameAnimation();
        var rotate = c.CreateScalarKeyFrameAnimation();
        var ease = c.CreateCubicBezierEasingFunction(new Vector2(.42f, 0), new Vector2(.58f, 1));
        // Sample one closed cycle, phase-shifted per light so startup is already composed.
        for (int i = 0; i <= 4; i++)
        {
            float t = i / 4f;
            float angle = (t + light.Phase) * MathF.Tau;
            float x = MathF.Sin(angle), y = MathF.Cos(angle);
            move.InsertKeyFrame(t, v.Offset + new Vector3(x * v.Size.X * .135f, y * height * .115f, 0), ease);
            rotate.InsertKeyFrame(t, 18 + 35 * x, ease);
            stretch.InsertKeyFrame(t, new Vector3(1 + y * .12f, 1 - y * .11f, 1), ease);
        }
        foreach (var anim in new KeyFrameAnimation[] { move, stretch, rotate })
        {
            anim.Duration = TimeSpan.FromSeconds(2 * light.Seconds * (calm ? 1.7 : 1));
            anim.IterationBehavior = AnimationIterationBehavior.Forever;
        }
        v.StartAnimation("Offset", move);
        v.StartAnimation("Scale", stretch);
        v.StartAnimation("RotationAngleInDegrees", rotate);
    }

    // Fixed premultiplied black/white dither, repeated from one 256-pixel tile.
    private static WriteableBitmap CreateGrain()
    {
        var bitmap = new WriteableBitmap(1536, 1024);
        var random = new Random(17);
        var tile = new byte[256 * 256 * 4];
        for (int i = 0; i < tile.Length; i += 4)
        {
            byte a = (byte)random.Next(0, 10);
            if (random.Next(2) == 1) tile[i] = tile[i + 1] = tile[i + 2] = a;
            tile[i + 3] = a;
        }
        using var pixels = bitmap.PixelBuffer.AsStream();
        for (int y = 0; y < bitmap.PixelHeight; y++)
        {
            for (int x = 0; x < bitmap.PixelWidth; x += 256)
            {
                pixels.Write(tile, (y % 256) * 1024, 1024);
            }
        }
        bitmap.Invalidate();
        return bitmap;
    }
}
