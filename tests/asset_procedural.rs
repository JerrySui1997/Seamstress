use texture_workshop::asset::procedural_alpha::*;

#[test]
fn shape_levels_and_composition_have_known_coverage() {
    let mut graph = AlphaGraph::soft_spot();
    assert_eq!(graph.sample([0.5, 0.5]).unwrap(), 1.);
    assert_eq!(graph.sample([0., 0.]).unwrap(), 0.);
    graph.nodes.push(AlphaNode::Constant { value: 0.25 });
    graph.nodes.push(AlphaNode::Combine {
        a: 0,
        b: 1,
        operation: Combine::Multiply,
    });
    graph.output = 2;
    assert_eq!(graph.sample([0.5, 0.5]).unwrap(), 0.25);
    graph.nodes.push(AlphaNode::Levels {
        input: 2,
        low: 0.,
        high: 0.5,
        invert: true,
    });
    graph.output = 3;
    assert_eq!(graph.sample([0.5, 0.5]).unwrap(), 0.5);
    assert_eq!(graph.sample([0., 0.]).unwrap(), 1.);
}

#[test]
fn graph_rejects_cycles_forward_edges_bad_ranges_and_excessive_work() {
    for nodes in [
        vec![AlphaNode::Levels {
            input: 0,
            low: 0.,
            high: 1.,
            invert: false,
        }],
        vec![AlphaNode::Constant { value: f32::NAN }],
        vec![AlphaNode::Constant { value: 2. }],
        vec![AlphaNode::Constant { value: 0. }; 33],
    ] {
        assert!(
            AlphaGraph {
                version: 1,
                nodes,
                output: 0
            }
            .validate()
            .is_err()
        );
    }
    let mut graph = AlphaGraph::soft_spot();
    graph.output = 2;
    assert!(graph.validate().is_err());
    graph.output = 0;
    graph.version = 9;
    assert!(graph.validate().is_err());
}

#[test]
fn noise_is_seeded_bounded_and_replayable_and_stripes_have_known_phase() {
    let a = AlphaGraph::grain(97);
    let b = AlphaGraph::grain(98);
    let mut different = false;
    for y in 0..17 {
        for x in 0..23 {
            let uv = [x as f32 / 22., y as f32 / 16.];
            let v = a.sample(uv).unwrap();
            assert!((0. ..=1.).contains(&v));
            assert_eq!(v, a.sample(uv).unwrap());
            different |= v != b.sample(uv).unwrap();
        }
    }
    assert!(different);
    let wire = serde_json::to_vec(&a).unwrap();
    assert_eq!(a, serde_json::from_slice::<AlphaGraph>(&wire).unwrap());
    let stripes = AlphaGraph {
        version: 1,
        nodes: vec![AlphaNode::Stripes {
            frequency: 4.,
            rotation_degrees: 0.,
            phase: 0.,
            width: 0.5,
            feather: 0.1,
        }],
        output: 0,
    };
    assert_eq!(stripes.sample([0.125, 0.2]).unwrap(), 1.);
    assert_eq!(stripes.sample([0., 0.2]).unwrap(), 0.);
}

#[test]
fn tiny_feathers_are_finite_at_exact_shape_edges() {
    for feather in [0., 1e-30, 1e-8] {
        let graph = AlphaGraph {
            version: 1,
            nodes: vec![AlphaNode::Rectangle {
                center: [0.5; 2],
                half_size: [0.25; 2],
                rotation_degrees: 0.,
                feather,
            }],
            output: 0,
        };
        assert_eq!(graph.sample([0.75, 0.5]).unwrap(), 0.);
        assert_eq!(graph.sample([0.5, 0.5]).unwrap(), 1.);
    }
}
