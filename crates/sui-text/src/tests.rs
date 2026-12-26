use crate::{
    FontFamilyStack, FontFeature, FontFeatures, FontRegistry, FontWeight, RegisteredFont,
    TextDirection, TextDocument, TextFlowDirection, TextLayoutCacheSnapshot, TextLayoutRequest,
    TextParagraph, TextParagraphStyle, TextSelection, TextSpan, TextStyle, TextSystem,
};
use cosmic_text::fontdb;
use sui_core::{Color, FontHandle, Point, Size};

mod portable_fonts;

fn load_test_font() -> RegisteredFont {
    RegisteredFont::from_bytes(include_bytes!("../assets/NotoSans-Regular.ttf").to_vec())
}

fn assert_same_font_data(actual: &[u8], expected: &[u8]) {
    assert!(
        actual == expected,
        "font bytes differ: actual_len={}, expected_len={}",
        actual.len(),
        expected.len()
    );
}

fn load_system_font_for_family(family: fontdb::Family<'static>) -> Option<RegisteredFont> {
    let mut font_db = fontdb::Database::new();
    font_db.load_system_fonts();
    let families = [family];
    let font_id = font_db
        .query(&fontdb::Query {
            families: &families,
            weight: fontdb::Weight::NORMAL,
            stretch: fontdb::Stretch::Normal,
            style: fontdb::Style::Normal,
        })
        .or_else(|| font_db.faces().next().map(|face| face.id))?;

    font_db.with_face_data(font_id, |font_data, face_index| {
        RegisteredFont::from_bytes(font_data.to_vec()).with_face_index(face_index)
    })
}

fn load_distinct_test_fonts() -> Option<(RegisteredFont, RegisteredFont)> {
    let candidates = [
        fontdb::Family::SansSerif,
        fontdb::Family::Serif,
        fontdb::Family::Monospace,
        fontdb::Family::Cursive,
    ];
    let fonts = candidates
        .into_iter()
        .filter_map(load_system_font_for_family)
        .collect::<Vec<_>>();

    for left_index in 0..fonts.len() {
        for right_index in (left_index + 1)..fonts.len() {
            if fonts[left_index].bytes() != fonts[right_index].bytes()
                || fonts[left_index].face_index() != fonts[right_index].face_index()
            {
                return Some((fonts[left_index].clone(), fonts[right_index].clone()));
            }
        }
    }

    None
}

fn find_fallback_font_case() -> Option<(RegisteredFont, char)> {
    let mut font_db = fontdb::Database::new();
    font_db.load_system_fonts();
    let candidates = ['🙂', '中', 'Ж', 'א', 'م', 'क'];

    for candidate in candidates {
        let mut missing_font_id = None;
        let mut fallback_found = false;

        for face_info in font_db.faces() {
            let Some(Some((supports_ascii, supports_candidate))) =
                font_db.with_face_data(face_info.id, |font_data, face_index| {
                    let face = ttf_parser::Face::parse(font_data, face_index).ok()?;
                    Some((
                        face.glyph_index('A').is_some(),
                        face.glyph_index(candidate).is_some(),
                    ))
                })
            else {
                continue;
            };

            fallback_found |= supports_candidate;
            if missing_font_id.is_none() && supports_ascii && !supports_candidate {
                missing_font_id = Some(face_info.id);
            }

            if missing_font_id.is_some() && fallback_found {
                break;
            }
        }

        if let Some(font_id) = missing_font_id.filter(|_| fallback_found)
            && let Some(font) = font_db.with_face_data(font_id, |font_data, face_index| {
                RegisteredFont::from_bytes(font_data.to_vec()).with_face_index(face_index)
            })
        {
            return Some((font, candidate));
        }
    }

    None
}

fn overlapping_range_indices(
    cluster_range: std::ops::Range<usize>,
    run_ranges: &[std::ops::Range<usize>],
) -> Option<std::ops::Range<usize>> {
    let overlaps = run_ranges
        .iter()
        .enumerate()
        .filter_map(|(index, run_range)| {
            if byte_ranges_overlap(&cluster_range, run_range) {
                Some(index)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    let start = *overlaps.first()?;
    let end = overlaps.last().copied().unwrap_or(start) + 1;
    Some(start..end)
}

fn byte_ranges_overlap(left: &std::ops::Range<usize>, right: &std::ops::Range<usize>) -> bool {
    if left.is_empty() {
        return right.start <= left.start && left.start <= right.end;
    }
    if right.is_empty() {
        return left.start <= right.start && right.start <= left.end;
    }
    left.start < right.end && right.start < left.end
}

fn assert_cluster_run_ranges(layout: &crate::TextLayout) {
    let run_ranges = layout
        .runs()
        .iter()
        .map(|run| run.byte_range.clone())
        .collect::<Vec<_>>();

    for cluster in layout.clusters() {
        assert!(cluster.glyph_range.start <= cluster.glyph_range.end);
        assert!(cluster.glyph_range.end <= layout.glyphs().len());
        assert!(cluster.run_range.start <= cluster.run_range.end);
        assert!(cluster.run_range.end <= layout.runs().len());
        assert_eq!(
            Some(cluster.run_range.clone()),
            overlapping_range_indices(cluster.byte_range.clone(), &run_ranges),
        );
    }
}

#[test]
fn text_system_shapes_text_and_reports_geometry() {
    let system = TextSystem::new();
    let layout = system
        .shape_text(
            "hello\nworld",
            Size::new(120.0, 48.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();

    assert_eq!(layout.box_size(), Size::new(120.0, 48.0));
    assert_eq!(layout.paragraphs().len(), 2);
    assert_eq!(layout.lines().len(), 2);
    assert_eq!(layout.runs().len(), 2);
    assert!(layout.lines()[1].rect.y() > layout.lines()[0].rect.y());
    assert!(!layout.glyphs().is_empty());
    assert!(layout.measurement().width > 0.0);
    assert!(layout.measurement().height >= layout.style().font_size);
    assert_eq!(layout.caret_rect(3).width(), 1.0);
    assert!(!layout.selection_rects(1..8).is_empty());
    assert!(layout.selection_bounds(1..8).is_some());
    assert!(
        layout
            .selection_geometry(&TextSelection::new(Default::default(), Default::default()))
            .rects
            .is_empty()
    );
}

#[test]
fn text_system_wraps_multi_line_paragraphs() {
    let system = TextSystem::new();
    let layout = system
        .shape_text(
            "hello wrapped world",
            Size::new(70.0, 80.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();

    assert_eq!(layout.paragraphs().len(), 1);
    assert!(layout.lines().len() >= 2);
    assert!(layout.runs().len() >= 2);
    assert!(layout.measurement().height > layout.style().line_height);
}

#[test]
fn text_system_uses_registered_font_handles() {
    let system = TextSystem::new();
    let handle = FontHandle::new(19);
    let mut fonts = FontRegistry::new();
    fonts.insert(handle, load_test_font());

    let layout = system
        .shape_text(
            "registered",
            Size::new(160.0, 28.0),
            TextStyle {
                font: Some(handle),
                ..TextStyle::new(Color::WHITE)
            },
            &fonts,
        )
        .unwrap();

    assert_eq!(layout.runs().len(), 1);
    assert_eq!(
        layout.run_face(0).face_index(),
        fonts.get(handle).unwrap().face_index()
    );
    assert_same_font_data(
        layout.run_face(0).bytes(),
        fonts.get(handle).unwrap().bytes(),
    );
}

#[test]
fn a_registered_font_keeps_the_buffer_it_was_given() {
    let bytes = include_bytes!("../assets/NotoSans-Regular.ttf").to_vec();
    let given = bytes.as_ptr() as usize;
    let font = RegisteredFont::try_from_bytes(bytes).unwrap();
    // The font reads the bytes where they were, not from a copy of them.
    assert_eq!(font.data_ptr(), given);

    let system = TextSystem::new();
    let handle = FontHandle::new(19);
    let mut fonts = FontRegistry::new();
    fonts.insert(handle, font);
    let layout = system
        .shape_text(
            "registered",
            Size::new(160.0, 28.0),
            TextStyle {
                font: Some(handle),
                ..TextStyle::new(Color::WHITE)
            },
            &fonts,
        )
        .unwrap();
    // So do the registry's copy of the font and the face a layout was shaped with.
    assert_eq!(fonts.get(handle).unwrap().data_ptr(), given);
    assert_eq!(layout.run_face(0).data_ptr(), given);
}

#[test]
fn woff_and_woff2_fonts_are_decoded_and_shape_text() {
    let system = TextSystem::new();
    for (index, data) in [
        &include_bytes!("../assets/NotoSans-Ag-subset.woff")[..],
        &include_bytes!("../assets/NotoSans-Ag-subset.woff2")[..],
    ]
    .into_iter()
    .enumerate()
    {
        let font = RegisteredFont::try_from_bytes(data.to_vec()).unwrap();
        assert_eq!(&font.bytes()[..4], &[0, 1, 0, 0], "decoded to TrueType");
        assert_eq!(font.family_name().as_deref(), Some("Noto Sans"));
        assert_eq!(RegisteredFont::from_bytes(data.to_vec()), font);

        let handle = FontHandle::new(40 + index as u64);
        let mut fonts = FontRegistry::new();
        fonts.insert(handle, font);
        let layout = system
            .shape_text(
                "Ag",
                Size::new(160.0, 28.0),
                TextStyle {
                    font: Some(handle),
                    ..TextStyle::new(Color::WHITE)
                },
                &fonts,
            )
            .unwrap();
        assert_same_font_data(
            layout.run_face(0).bytes(),
            fonts.get(handle).unwrap().bytes(),
        );
    }
}

#[test]
fn checked_font_data_rejects_other_data_and_broken_web_fonts() {
    assert!(RegisteredFont::try_from_bytes(b"not a font".to_vec()).is_err());
    let mut truncated = include_bytes!("../assets/NotoSans-Ag-subset.woff2").to_vec();
    truncated.truncate(64);
    assert!(RegisteredFont::try_from_bytes(truncated.clone()).is_err());
    // The unchecked constructor keeps data it cannot decode.
    assert_eq!(
        RegisteredFont::from_bytes(truncated.clone()).bytes(),
        truncated
    );
    assert_eq!(load_test_font().family_name().as_deref(), Some("Noto Sans"));
}

#[test]
fn text_system_reuses_font_context_across_layout_cache_misses() {
    let system = TextSystem::new();
    let fonts = FontRegistry::new();

    for text in ["first uncached layout", "second uncached layout"] {
        system
            .shape_text(
                text,
                Size::new(180.0, 28.0),
                TextStyle::new(Color::WHITE),
                &fonts,
            )
            .unwrap();
    }

    assert_eq!(system.layout_cache_snapshot().misses, 2);
    assert_eq!(system.font_context_build_count(), 1);
}

#[test]
fn text_system_rebuilds_font_context_after_registered_fonts_change() {
    let system = TextSystem::new();
    let empty_fonts = FontRegistry::new();
    system
        .shape_text(
            "default font",
            Size::new(180.0, 28.0),
            TextStyle::new(Color::WHITE),
            &empty_fonts,
        )
        .unwrap();

    let handle = FontHandle::new(23);
    let mut registered_fonts = FontRegistry::new();
    registered_fonts.insert(handle, load_test_font());
    for text in ["first registered layout", "second registered layout"] {
        system
            .shape_text(
                text,
                Size::new(180.0, 28.0),
                TextStyle {
                    font: Some(handle),
                    ..TextStyle::new(Color::WHITE)
                },
                &registered_fonts,
            )
            .unwrap();
    }

    assert_eq!(system.font_context_build_count(), 2);
}

#[test]
fn registered_face_cache_is_scoped_per_font_registry() {
    let Some((first_font, second_font)) = load_distinct_test_fonts() else {
        return;
    };

    let system = TextSystem::new();
    let handle = FontHandle::new(39);
    let style = TextStyle {
        font: Some(handle),
        ..TextStyle::new(Color::WHITE)
    };

    let mut first_registry = FontRegistry::new();
    first_registry.insert(handle, first_font.clone());
    let first = system
        .shape_text(
            "registered",
            Size::new(160.0, 28.0),
            style.clone(),
            &first_registry,
        )
        .unwrap();

    let mut second_registry = FontRegistry::new();
    second_registry.insert(handle, second_font.clone());
    let second = system
        .shape_text(
            "registered",
            Size::new(160.0, 28.0),
            style,
            &second_registry,
        )
        .unwrap();

    assert_same_font_data(first.run_face(0).bytes(), first_font.bytes());
    assert_eq!(first.run_face(0).face_index(), first_font.face_index());
    assert_same_font_data(second.run_face(0).bytes(), second_font.bytes());
    assert_eq!(second.run_face(0).face_index(), second_font.face_index());
}

#[test]
fn text_system_reuses_cached_layouts_across_color_changes() {
    let system = TextSystem::new();
    let layout = system
        .shape_text(
            "cached",
            Size::new(120.0, 24.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();

    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 1,
            hits: 0,
            misses: 1,
        }
    );
    assert_eq!(layout.style().color, Color::WHITE);

    let second = system
        .shape_text(
            "cached",
            Size::new(120.0, 24.0),
            TextStyle::new(Color::rgba(0.2, 0.7, 0.9, 1.0)),
            &FontRegistry::new(),
        )
        .unwrap();

    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 1,
            hits: 1,
            misses: 1,
        }
    );
    assert_eq!(second.style().color, Color::rgba(0.2, 0.7, 0.9, 1.0));
    assert!(second.shares_storage_with(&layout));
    assert_eq!(second.id(), layout.id());
    // The two share what was shaped, and draw it in different colors.
    assert_ne!(second.version(), layout.version());
    assert_eq!(second.glyphs(), layout.glyphs());
}

#[test]
fn text_system_caches_distinct_layouts_per_weight() {
    let system = TextSystem::new();
    let shape = |weight| {
        system
            .shape_text(
                "weighted",
                Size::new(120.0, 24.0),
                TextStyle {
                    weight,
                    ..TextStyle::new(Color::WHITE)
                },
                &FontRegistry::new(),
            )
            .unwrap()
    };

    shape(FontWeight::NORMAL);
    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 1,
            hits: 0,
            misses: 1,
        }
    );

    // A different weight is a distinct layout, not a cache reuse.
    shape(FontWeight::BOLD);
    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 2,
            hits: 0,
            misses: 2,
        }
    );

    // Re-requesting the original weight hits the cache.
    shape(FontWeight::NORMAL);
    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 2,
            hits: 1,
            misses: 2,
        }
    );
}

#[test]
fn text_system_caches_distinct_layouts_per_family_stack() {
    let system = TextSystem::new();
    let shape = |font_families| {
        system
            .shape_text(
                "family stack",
                Size::new(160.0, 24.0),
                TextStyle {
                    font_families: Some(font_families),
                    ..TextStyle::new(Color::WHITE)
                },
                &FontRegistry::new(),
            )
            .unwrap()
    };
    let sans = FontFamilyStack::new("ui-sans-serif", &[]);
    let system_ui = FontFamilyStack::new("system-ui", &[]);

    shape(sans);
    shape(system_ui);
    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 2,
            hits: 0,
            misses: 2,
        }
    );

    shape(sans);
    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 2,
            hits: 1,
            misses: 2,
        }
    );
}

#[test]
fn text_system_caches_distinct_layouts_per_features() {
    let system = TextSystem::new();
    let shape = |features| {
        system
            .shape_text(
                "ligatures",
                Size::new(160.0, 24.0),
                TextStyle {
                    features,
                    ..TextStyle::new(Color::WHITE)
                },
                &FontRegistry::new(),
            )
            .unwrap()
    };

    shape(FontFeatures::new());
    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 1,
            hits: 0,
            misses: 1,
        }
    );

    let mut no_ligatures = FontFeatures::new();
    no_ligatures.disable(FontFeature::STANDARD_LIGATURES);

    // Distinct feature settings -> distinct cache entry.
    shape(no_ligatures.clone());
    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 2,
            hits: 0,
            misses: 2,
        }
    );

    // Same feature settings -> cache hit.
    shape(no_ligatures);
    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 2,
            hits: 1,
            misses: 2,
        }
    );
}

#[test]
fn text_system_reuses_cached_registered_font_layouts_across_color_changes() {
    let system = TextSystem::new();
    let handle = FontHandle::new(29);
    let mut fonts = FontRegistry::new();
    fonts.insert(handle, load_test_font());

    let layout = system
        .shape_text(
            "registered cached",
            Size::new(180.0, 28.0),
            TextStyle {
                font: Some(handle),
                ..TextStyle::new(Color::WHITE)
            },
            &fonts,
        )
        .unwrap();

    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 1,
            hits: 0,
            misses: 1,
        }
    );

    let second = system
        .shape_text(
            "registered cached",
            Size::new(180.0, 28.0),
            TextStyle {
                font: Some(handle),
                color: Color::rgba(0.3, 0.8, 0.4, 1.0),
                ..TextStyle::default()
            },
            &fonts,
        )
        .unwrap();

    assert_eq!(
        system.layout_cache_snapshot(),
        TextLayoutCacheSnapshot {
            entries: 1,
            hits: 1,
            misses: 1,
        }
    );
    assert_eq!(second.style().color, Color::rgba(0.3, 0.8, 0.4, 1.0));
    assert!(second.shares_storage_with(&layout));
    assert_eq!(second.id(), layout.id());
    // The two share what was shaped, and draw it in different colors.
    assert_ne!(second.version(), layout.version());
    assert_eq!(second.glyphs(), layout.glyphs());
    assert_same_font_data(second.run_face(0).bytes(), layout.run_face(0).bytes());
}

#[test]
fn layout_document_keeps_paragraph_and_span_structure() {
    let system = TextSystem::new();
    let document = TextDocument {
        paragraphs: vec![
            TextParagraph {
                style: Default::default(),
                spans: vec![
                    TextSpan::new("hel", TextStyle::new(Color::WHITE)),
                    TextSpan::new("lo", TextStyle::new(Color::BLACK)),
                ],
            },
            TextParagraph::new("world", TextStyle::new(Color::WHITE)),
        ],
    };

    let layout = system
        .layout_document(
            TextLayoutRequest::new(document).with_box_size(Size::new(200.0, 64.0)),
            &FontRegistry::new(),
        )
        .unwrap();

    assert_eq!(layout.document().paragraphs.len(), 2);
    assert_eq!(layout.paragraphs().len(), 2);
    assert_eq!(layout.lines().len(), 2);
    assert_eq!(layout.runs().len(), 3);
    assert_eq!(layout.run_style(0).color, Color::WHITE);
    assert_eq!(layout.run_style(1).color, Color::BLACK);
    assert_eq!(layout.text(), "hello\nworld");
    assert_eq!(layout.runs()[0].byte_range, 0..3);
    assert_eq!(layout.runs()[1].byte_range, 3..5);
}

#[test]
fn layout_document_preserves_mixed_faces_on_runs_and_glyphs() {
    let Some((left_font, right_font)) = load_distinct_test_fonts() else {
        return;
    };

    let system = TextSystem::new();
    let left_handle = FontHandle::new(101);
    let right_handle = FontHandle::new(102);
    let mut fonts = FontRegistry::new();
    fonts.insert(left_handle, left_font.clone());
    fonts.insert(right_handle, right_font.clone());

    let document = TextDocument {
        paragraphs: vec![TextParagraph {
            style: Default::default(),
            spans: vec![
                TextSpan::new(
                    "left",
                    TextStyle {
                        font: Some(left_handle),
                        ..TextStyle::new(Color::WHITE)
                    },
                ),
                TextSpan::new(
                    "right",
                    TextStyle {
                        font: Some(right_handle),
                        color: Color::BLACK,
                        ..TextStyle::default()
                    },
                ),
            ],
        }],
    };

    let layout = system
        .layout_document(
            TextLayoutRequest::new(document).with_box_size(Size::new(240.0, 40.0)),
            &fonts,
        )
        .unwrap();

    let distinct_faces = layout
        .runs()
        .iter()
        .map(|run| run.face_index)
        .collect::<std::collections::BTreeSet<_>>();
    assert!(distinct_faces.len() >= 2);
    assert!(
        layout
            .glyphs()
            .iter()
            .any(|glyph| glyph.face_index != layout.glyphs()[0].face_index)
    );
    assert_eq!(layout.glyphs()[0].span_id.paragraph_index, 0);
    assert_eq!(layout.glyphs()[0].span_id.span_index, 0);
    assert!(
        layout
            .glyphs()
            .iter()
            .any(|glyph| glyph.span_id.span_index == 1)
    );
    assert_cluster_run_ranges(&layout);
}

#[test]
fn fallback_layout_exposes_non_explicit_faces_on_runs_and_glyphs() {
    let Some((explicit_font, fallback_char)) = find_fallback_font_case() else {
        return;
    };

    let system = TextSystem::new();
    let handle = FontHandle::new(103);
    let mut fonts = FontRegistry::new();
    fonts.insert(handle, explicit_font.clone());

    let layout = system
        .shape_text(
            format!("A{fallback_char}B"),
            Size::new(200.0, 32.0),
            TextStyle {
                font: Some(handle),
                ..TextStyle::new(Color::WHITE)
            },
            &fonts,
        )
        .unwrap();

    let primary_bytes = explicit_font.bytes();
    assert!(layout.faces().len() >= 2);
    assert!(
        layout
            .runs()
            .iter()
            .enumerate()
            .any(|(index, _)| { layout.run_face(index).bytes() != primary_bytes })
    );
    assert!(
        layout
            .glyphs()
            .iter()
            .any(|glyph| layout.glyph_face(glyph).bytes() != primary_bytes)
    );
    for glyph in layout.glyphs() {
        assert_eq!(glyph.face_index, layout.runs()[glyph.run_index].face_index);
    }
    assert_cluster_run_ranges(&layout);
}

#[test]
fn fallback_faces_keep_stable_shared_bytes_across_layout_builds() {
    let Some((explicit_font, fallback_char)) = find_fallback_font_case() else {
        return;
    };

    let system = TextSystem::new();
    let handle = FontHandle::new(104);
    let mut fonts = FontRegistry::new();
    fonts.insert(handle, explicit_font.clone());
    let style = TextStyle {
        font: Some(handle),
        ..TextStyle::new(Color::WHITE)
    };

    let first = system
        .shape_text(
            format!("A{fallback_char}B"),
            Size::new(200.0, 32.0),
            style.clone(),
            &fonts,
        )
        .unwrap();
    let second = system
        .shape_text(
            format!("A{fallback_char}B"),
            Size::new(201.0, 32.0),
            style,
            &fonts,
        )
        .unwrap();

    let primary_bytes = explicit_font.bytes();
    let first_fallback = first
        .glyphs()
        .iter()
        .find_map(|glyph| {
            let face = first.glyph_face(glyph);
            (face.bytes() != primary_bytes).then(|| face.clone())
        })
        .expect("expected fallback glyph face in first layout");
    let second_fallback = second
        .glyphs()
        .iter()
        .find_map(|glyph| {
            let face = second.glyph_face(glyph);
            (face.bytes() != primary_bytes).then(|| face.clone())
        })
        .expect("expected fallback glyph face in second layout");

    assert_eq!(first_fallback.face_index(), second_fallback.face_index());
    assert_eq!(first_fallback.data_len(), second_fallback.data_len());
    assert_eq!(first_fallback.data_ptr(), second_fallback.data_ptr());
    assert_eq!(first_fallback.bytes(), second_fallback.bytes());
}

#[test]
fn run_views_and_glyph_instances_expose_renderer_context() {
    let system = TextSystem::new();
    let document = TextDocument {
        paragraphs: vec![TextParagraph {
            style: Default::default(),
            spans: vec![
                TextSpan::new("hello", TextStyle::new(Color::WHITE)),
                TextSpan::new(" world", TextStyle::new(Color::BLACK)),
            ],
        }],
    };

    let layout = system
        .layout_document(
            TextLayoutRequest::new(document).with_box_size(Size::new(200.0, 40.0)),
            &FontRegistry::new(),
        )
        .unwrap();

    let run_views = layout.run_views().collect::<Vec<_>>();
    assert_eq!(run_views.len(), layout.runs().len());
    assert_eq!(run_views[0].style.color, Color::WHITE);
    assert_eq!(run_views[1].style.color, Color::BLACK);
    assert_eq!(
        run_views[0].glyphs.len(),
        layout.runs()[0].glyph_range.len()
    );
    assert_eq!(
        run_views[1].clusters.len(),
        layout.runs()[1].cluster_range.len()
    );

    let glyph_instances = layout.glyph_instances().collect::<Vec<_>>();
    assert_eq!(glyph_instances.len(), layout.glyphs().len());
    for instance in glyph_instances {
        assert_eq!(instance.run.line_index, instance.glyph.line_index);
        assert_eq!(instance.line.paragraph_index, instance.run.paragraph_index);
        assert_eq!(instance.run.face_index, instance.glyph.face_index);
        assert_eq!(
            instance.face.face_index(),
            layout.glyph_face(instance.glyph).face_index()
        );
        assert_eq!(
            instance.style.color,
            layout.glyph_style(instance.glyph).color
        );
    }
}

#[test]
fn line_window_exposes_visible_layout_slice() {
    let system = TextSystem::new();
    let layout = system
        .shape_text(
            "this is a wrapped line window test",
            Size::new(75.0, 120.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();

    assert!(layout.lines().len() >= 2);
    let window = layout.line_window(0..1);
    assert_eq!(window.lines().len(), 1);
    assert_eq!(window.glyphs().len(), layout.lines()[0].glyph_range.len());
    assert_eq!(window.glyph_instances().count(), window.glyphs().len());
    assert!(window.bounds().height() > 0.0);
}

#[test]
fn hit_testing_maps_points_back_to_text_offsets() {
    let system = TextSystem::new();
    let layout = system
        .shape_text(
            "this is a wrapped hit test line",
            Size::new(75.0, 120.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();

    assert!(layout.lines().len() >= 2);
    let first_line = &layout.lines()[0];
    let second_line = &layout.lines()[1];

    let start = layout.hit_test_point(Point::new(first_line.rect.x(), first_line.rect.y() + 2.0));
    let middle = layout.hit_test_point(Point::new(
        first_line.rect.x() + 24.0,
        first_line.rect.y() + 2.0,
    ));
    let next_line = layout.hit_test_point(Point::new(
        second_line.rect.x() + (second_line.rect.width() * 0.5),
        second_line.rect.y() + (second_line.rect.height() * 0.5),
    ));

    assert_eq!(start.utf8_offset, 0);
    assert!(middle.utf8_offset > start.utf8_offset);
    assert!(next_line.utf8_offset > middle.utf8_offset);
}

#[test]
fn auto_direction_layout_exposes_mixed_ltr_and_rtl_runs() {
    let system = TextSystem::new();
    let layout = system
        .shape_text(
            "cursor abc אבג 123 مرحبا",
            Size::new(320.0, 40.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();

    let directions = layout
        .runs()
        .iter()
        .map(|run| run.direction)
        .collect::<std::collections::HashSet<_>>();

    assert!(directions.contains(&TextFlowDirection::LeftToRight));
    assert!(directions.contains(&TextFlowDirection::RightToLeft));
    assert_cluster_run_ranges(&layout);
}

#[test]
fn explicit_rtl_paragraph_places_caret_progression_from_the_right() {
    let system = TextSystem::new();
    let document = TextDocument {
        paragraphs: vec![TextParagraph {
            style: TextParagraphStyle {
                direction: TextDirection::RightToLeft,
                ..Default::default()
            },
            spans: vec![TextSpan::new("שלום עולם", TextStyle::new(Color::WHITE))],
        }],
    };

    let layout = system
        .layout_document(
            TextLayoutRequest::new(document).with_box_size(Size::new(240.0, 40.0)),
            &FontRegistry::new(),
        )
        .unwrap();

    let start_caret = layout.caret_rect(0);
    let end_caret = layout.caret_rect(layout.text().len());

    assert_eq!(layout.lines()[0].direction, TextFlowDirection::RightToLeft);
    assert!(
        start_caret.x() >= end_caret.x(),
        "expected RTL caret progression to begin at the right edge, start={start_caret:?} end={end_caret:?}"
    );
}

#[test]
fn explicit_direction_aligns_paragraphs_by_their_start_and_end_edges() {
    let system = TextSystem::new();
    let line_rect = |text: &str, direction: TextDirection, align: crate::TextAlign| {
        let document = TextDocument {
            paragraphs: vec![TextParagraph {
                style: TextParagraphStyle {
                    direction,
                    align,
                    ..Default::default()
                },
                spans: vec![TextSpan::new(text, TextStyle::new(Color::WHITE))],
            }],
        };
        system
            .layout_document(
                TextLayoutRequest::new(document).with_box_size(Size::new(400.0, 40.0)),
                &FontRegistry::new(),
            )
            .unwrap()
            .lines()[0]
            .rect
    };
    // Hebrew reads right to left by itself; English is embedded in the
    // right-to-left paragraph.
    for text in ["שלום עולם", "hello world"] {
        let start = line_rect(text, TextDirection::RightToLeft, crate::TextAlign::Start);
        assert!(start.x() > 200.0, "{text}: {start:?} starts at the right");
        let end = line_rect(text, TextDirection::RightToLeft, crate::TextAlign::End);
        assert!(end.max_x() < 200.0, "{text}: {end:?} ends at the left");
        let start = line_rect(text, TextDirection::LeftToRight, crate::TextAlign::Start);
        assert!(
            start.max_x() < 200.0,
            "{text}: {start:?} starts at the left"
        );
        let end = line_rect(text, TextDirection::LeftToRight, crate::TextAlign::End);
        assert!(end.x() > 200.0, "{text}: {end:?} ends at the right");
    }
}

#[test]
fn wrapped_selection_geometry_spans_multiple_lines() {
    let system = TextSystem::new();
    let layout = system
        .shape_text(
            "The validation surface should preserve selection rectangles across wrapped lines without collapsing everything into one strip.",
            Size::new(96.0, 160.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();

    let rects = layout.selection_rects(10..72);
    let bounds = layout.selection_bounds(10..72);

    assert!(layout.lines().len() >= 2);
    assert!(
        rects.len() >= 2,
        "expected multi-line selection geometry, got {rects:?}"
    );
    assert!(bounds.is_some());
}

#[test]
fn persistent_layout_handle_survives_relayout() {
    let system = TextSystem::new();
    let first = system
        .shape_text_persistent(
            None,
            "alpha",
            Size::new(120.0, 24.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();

    let second = system
        .shape_text_persistent(
            Some(first.handle()),
            "beta beta",
            Size::new(160.0, 24.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();

    assert_eq!(first.handle(), second.handle());
    assert_ne!(first.version(), second.version());

    let registry = system.text_layout_registry();
    let resolved = registry
        .get(second.handle())
        .expect("persistent layout handle should resolve from the registry snapshot");
    assert_eq!(resolved.text(), "beta beta");
    assert_eq!(resolved.version(), second.version());
}

#[test]
fn adopted_layouts_register_content_derived_handles() {
    let system = TextSystem::new();
    let layout = system
        .shape_text(
            "adopted",
            Size::new(120.0, 24.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();

    let persistent = system.adopt_layout(layout.clone());
    assert_eq!(persistent.handle().get(), layout.id().get());

    let registry = system.text_layout_registry();
    let resolved = registry
        .get(persistent.handle())
        .expect("adopted layout should be inserted into the registry snapshot");
    assert_eq!(resolved.text(), layout.text());
    assert_eq!(resolved.version(), layout.version());
}

#[test]
fn a_layout_shaped_again_in_another_color_has_another_version() {
    let system = TextSystem::new();
    let shape = |handle, color| {
        system
            .shape_text_persistent(
                handle,
                "ink",
                Size::new(120.0, 24.0),
                TextStyle::new(color),
                &FontRegistry::new(),
            )
            .unwrap()
    };

    let white = shape(None, Color::WHITE);
    let again = shape(Some(white.handle()), Color::WHITE);
    assert_eq!(again.version(), white.version());

    // Nothing but the color differs, so the glyphs are the same ones. A draw
    // recorded for the white text must still not pass for the black text.
    let black = shape(Some(white.handle()), Color::BLACK);
    assert_eq!(black.handle(), white.handle());
    assert_eq!(black.glyphs(), white.glyphs());
    assert_ne!(black.version(), white.version());

    let registry = system.text_layout_registry();
    assert!(
        crate::ShapedText::new(Point::ZERO, &black)
            .resolve(&registry)
            .is_some()
    );
    assert!(
        crate::ShapedText::new(Point::ZERO, &white)
            .resolve(&registry)
            .is_none()
    );
}

#[test]
fn registry_snapshots_isolate_replacements_and_pruning_across_many_handles() {
    use crate::{TextLayoutHandle, TextLayoutRegistry};
    use std::collections::HashSet;

    let system = TextSystem::new();
    let layout = |text| {
        system
            .shape_text(
                text,
                Size::new(120.0, 24.0),
                TextStyle::new(Color::WHITE),
                &FontRegistry::new(),
            )
            .unwrap()
    };
    let first = layout("first");
    let second = layout("second");
    let mut registry = TextLayoutRegistry::default();
    let handles = (1..=128).map(TextLayoutHandle::new).collect::<Vec<_>>();
    for &handle in &handles {
        registry.insert(handle, first.clone());
    }
    let original = registry.clone();
    registry.insert(handles[32], second.clone());
    assert_eq!(registry.len(), handles.len());
    let keep = HashSet::from([handles[0], handles[1], handles[32]]);
    registry.retain_handles(&keep);
    assert_eq!(registry.len(), keep.len());
    assert_eq!(
        registry
            .iter()
            .map(|(handle, _)| handle)
            .collect::<HashSet<_>>(),
        keep
    );
    assert_eq!(registry.get(handles[0]), Some(&first));
    assert_eq!(registry.get(handles[32]), Some(&second));
    registry.retain_handles(&HashSet::new());
    assert_eq!(registry, TextLayoutRegistry::default());
    assert_eq!(original.len(), handles.len());
    assert!(
        handles
            .iter()
            .all(|&handle| original.get(handle) == Some(&first))
    );
}

#[test]
fn persistent_layout_registry_retains_only_active_handles() {
    let system = TextSystem::new();
    let first = system
        .shape_text_persistent(
            None,
            "first",
            Size::new(120.0, 24.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();
    let second = system
        .shape_text_persistent(
            None,
            "second",
            Size::new(120.0, 24.0),
            TextStyle::new(Color::WHITE),
            &FontRegistry::new(),
        )
        .unwrap();

    let registry = system.text_layout_registry();
    assert_eq!(registry.len(), 2);
    assert!(registry.contains(first.handle()));
    assert!(registry.contains(second.handle()));

    system.retain_persistent_layouts(&std::collections::HashSet::from([first.handle()]));

    let registry = system.text_layout_registry();
    assert_eq!(registry.len(), 1);
    assert!(registry.contains(first.handle()));
    assert!(!registry.contains(second.handle()));
}

#[test]
fn baseline_places_odd_leading_below_text_and_preserves_tiny_metrics() {
    let offset = crate::TextLine::baseline_offset;
    // Rounded metrics are 11 above and 4 below. Split the extra five units
    // as two above and three below, and floor negative leading as well.
    assert_eq!(offset(10.7, 3.6, 20.), 13.);
    assert_eq!(offset(10.7, 3.6, 12.), 9.);
    assert_eq!(offset(10.7, 3.6, 20.75), 13.);
    assert_eq!(offset(2.25, 0.5, 3.), 2.375);
}

#[test]
fn zoom_adjusts_the_baseline_like_directly_sized_multiline_text() {
    let system = TextSystem::new();
    let handle = FontHandle::new(9054);
    let mut registry = FontRegistry::new();
    registry.insert(handle, load_test_font());
    let layout = |zoom: f32| {
        system
            .shape_text(
                "Upper\nlower",
                Size::new(160. * zoom, 40. * zoom),
                TextStyle {
                    font: Some(handle),
                    font_size: 12. * zoom,
                    line_height: 20. * zoom,
                    ..TextStyle::default()
                },
                &registry,
            )
            .unwrap()
    };
    let small = layout(1.);
    assert_eq!(small.lines().len(), 2);
    for zoom in [0.5, 1., 1.25, 2., 4.] {
        let scaled = layout(zoom);
        assert_eq!(scaled.lines().len(), small.lines().len());
        for (a, b) in small.lines().iter().zip(scaled.lines()) {
            let baseline = (a.baseline + a.baseline_shift_for_zoom(zoom)) * zoom;
            assert!((baseline - b.baseline).abs() < 1e-4, "zoom {zoom}");
        }
    }
}

#[test]
fn unbounded_box_dimensions_size_the_box_to_the_text() {
    let system = TextSystem::new();
    let fonts = FontRegistry::new();
    let style = TextStyle::new(Color::BLACK);
    let text = "several words that wrap onto more than one line";

    // An infinite height does not center the lines in an infinitely tall
    // box: they start at the top, and the box is as tall as the text.
    let unbounded = system
        .shape_text(text, Size::new(120.0, f32::INFINITY), style.clone(), &fonts)
        .unwrap();
    assert!(unbounded.lines().len() > 1);
    let height = unbounded.measurement().height;
    assert!(height.is_finite() && height > 0.0);
    assert_eq!(unbounded.box_size(), Size::new(120.0, height));
    let first_line = &unbounded.lines()[0];
    assert!(
        first_line.baseline > 0.0 && first_line.baseline <= style.line_height,
        "the first baseline sits in the first line box: {}",
        first_line.baseline
    );
    assert!(
        unbounded
            .glyphs()
            .iter()
            .all(|glyph| glyph.origin_x.is_finite() && glyph.origin_y.is_finite())
    );

    // It lays out like a box exactly as tall as the text.
    let fitted = system
        .shape_text(text, Size::new(120.0, height), style.clone(), &fonts)
        .unwrap();
    assert_eq!(fitted.lines()[0].baseline, first_line.baseline);

    // An infinite width does not wrap, even when centering.
    let mut document = TextDocument::from_plain_text(text, style);
    document.paragraphs[0].style.align = crate::TextAlign::Center;
    let one_line = system
        .layout_document(
            TextLayoutRequest::new(document).with_box_size(Size::new(f32::INFINITY, f32::INFINITY)),
            &fonts,
        )
        .unwrap();
    assert_eq!(one_line.lines().len(), 1);
    assert!(one_line.box_size().width.is_finite());
    assert!(
        one_line
            .glyphs()
            .iter()
            .all(|glyph| glyph.origin_x.is_finite() && glyph.origin_y.is_finite())
    );
}

#[test]
fn resolved_faces_name_their_family() {
    let face = crate::ResolvedTextFace::from_bytes(
        std::sync::Arc::from(crate::BUNDLED_NOTO_SANS_REGULAR_FONT),
        0,
    );
    assert_eq!(face.family_name().as_deref(), Some("Noto Sans"));
    let not_a_font = crate::ResolvedTextFace::from_bytes(std::sync::Arc::from(&[0_u8; 4][..]), 0);
    assert_eq!(not_a_font.family_name(), None);
}

#[test]
fn selection_covers_the_selected_text_in_mixed_directions() {
    let system = TextSystem::new();
    // "abc " is bytes 0..4, the Hebrew word 4..12, and " def" 12..16.
    let text = "abc \u{5e9}\u{5dc}\u{5d5}\u{5dd} def";
    let layout_in = |direction: TextDirection| {
        let document = TextDocument {
            paragraphs: vec![TextParagraph {
                style: TextParagraphStyle {
                    direction,
                    ..Default::default()
                },
                spans: vec![TextSpan::new(text, TextStyle::new(Color::WHITE))],
            }],
        };
        system
            .layout_document(
                TextLayoutRequest::new(document).with_box_size(Size::new(400.0, 40.0)),
                &FontRegistry::new(),
            )
            .unwrap()
    };
    let extent = |layout: &crate::TextLayout, range: std::ops::Range<usize>| {
        layout
            .glyphs()
            .iter()
            .filter(|glyph| range.contains(&glyph.cluster))
            .map(|glyph| (glyph.origin_x, glyph.origin_x + glyph.advance.x))
            .fold((f32::MAX, f32::MIN), |(left, right), (a, b)| {
                (left.min(a.min(b)), right.max(a.max(b)))
            })
    };

    // The English run at the end of a right-to-left paragraph.
    let rtl = layout_in(TextDirection::RightToLeft);
    let rects = rtl.selection_rects(13..16);
    let (left, right) = extent(&rtl, 13..16);
    assert_eq!(rects.len(), 1, "{rects:?}");
    assert!(
        (rects[0].x() - left).abs() < 0.5,
        "{rects:?} vs {left}..{right}"
    );
    assert!(
        (rects[0].max_x() - right).abs() < 0.5,
        "{rects:?} vs {left}..{right}"
    );

    // "c " and the first two Hebrew letters: the Hebrew reads right to left,
    // so the selection is two pieces with the rest of the word between them.
    let ltr = layout_in(TextDirection::LeftToRight);
    let rects = ltr.selection_rects(2..8);
    let hebrew = extent(&ltr, 4..12);
    assert_eq!(rects.len(), 2, "{rects:?}");
    assert!(
        (rects[0].x() - extent(&ltr, 2..3).0).abs() < 0.5,
        "{rects:?}"
    );
    assert!(
        (rects[1].max_x() - hebrew.1).abs() < 0.5,
        "{rects:?} vs {hebrew:?}"
    );
    assert!(rects[1].x() > hebrew.0 + 1.0, "{rects:?} vs {hebrew:?}");
}

#[test]
fn degenerate_font_sizes_and_line_heights_measure_without_panicking() {
    let system = TextSystem::new();
    let fonts = FontRegistry::new();
    for (font_size, line_height) in [
        (14.0, 0.0),
        (0.0, 18.0),
        (0.0, 0.0),
        (-4.0, -2.0),
        (f32::NAN, f32::NAN),
        (f32::INFINITY, f32::INFINITY),
    ] {
        let style = TextStyle {
            font_size,
            line_height,
            ..TextStyle::default()
        };
        let measurement = system
            .measure_text("Hello\nworld", style.clone(), &fonts)
            .expect("degenerate styles still measure");
        assert!(
            measurement.width.is_finite() && measurement.height.is_finite(),
            "{font_size} / {line_height}: {measurement:?}"
        );
        let size = system
            .measure_text_size("Hello", style.clone(), &fonts)
            .expect("degenerate styles still measure");
        assert!(size.width.is_finite() && size.height.is_finite());
        system
            .layout_document(
                TextLayoutRequest::new(TextDocument::from_plain_text("Hello", style))
                    .with_box_size(Size::new(40.0, 40.0)),
                &fonts,
            )
            .expect("degenerate styles still lay out");
    }
}

#[test]
fn indented_paragraph_wraps_and_starts_inside_its_indent() {
    let system = TextSystem::new();
    let style = TextStyle::new(Color::WHITE);
    let text = "one two three four five six seven eight nine ten";
    let layout_with = |indent: f32, width: f32| {
        let document = TextDocument {
            paragraphs: vec![
                TextParagraph::new("lead", style.clone()),
                TextParagraph {
                    style: TextParagraphStyle {
                        indent,
                        ..Default::default()
                    },
                    spans: vec![TextSpan::new(text, style.clone())],
                },
            ],
        };
        system
            .layout_document(
                TextLayoutRequest::new(document).with_box_size(Size::new(width, f32::INFINITY)),
                &FontRegistry::new(),
            )
            .expect("layout an indented paragraph")
    };
    let second_paragraph = |layout: &crate::TextLayout| {
        layout
            .lines()
            .iter()
            .filter(|line| line.paragraph_index == 1)
            .cloned()
            .collect::<Vec<_>>()
    };

    let plain = layout_with(0.0, 160.0);
    let indented = layout_with(40.0, 160.0);
    let narrow = layout_with(0.0, 120.0);
    let lines = second_paragraph(&indented);
    assert!(lines.len() > 1, "the paragraph wraps");
    assert_eq!(
        lines.len(),
        second_paragraph(&narrow).len(),
        "it wraps within the width its indent leaves"
    );
    assert!(lines.len() >= second_paragraph(&plain).len());
    for line in &lines {
        assert!(
            (line.rect.x() - 40.0).abs() < 0.01,
            "line at {:?}",
            line.rect
        );
        assert!(line.rect.max_x() <= 160.5, "line at {:?}", line.rect);
    }
    assert_eq!(
        indented.lines()[0].rect.x(),
        0.0,
        "the paragraph before it is not moved"
    );

    // Hit tests and selection follow the moved text.
    let first = &lines[0];
    let start = first.byte_range.start;
    let hit = indented.hit_test_point(Point::new(40.5, first.rect.y() + first.rect.height() * 0.5));
    assert_eq!(hit.utf8_offset, start);
    let selected = indented.selection_rects(start..start + 3);
    assert!(
        (selected[0].x() - 40.0).abs() < 0.5,
        "selection at {selected:?}"
    );

    // Unwrapped, the paragraph is as wide as its indent and its text.
    let free = layout_with(40.0, f32::INFINITY);
    let free_plain = layout_with(0.0, f32::INFINITY);
    assert!(
        (free.measurement().width - (free_plain.measurement().width + 40.0)).abs() < 0.01,
        "{} against {}",
        free.measurement().width,
        free_plain.measurement().width
    );
}
