# Diagrams

One of each kind that annie draws.

```mermaid
flowchart TD
    A[Christmas] -->|Get money| B(Go shopping)
    B --> C{Let me think}
    C -->|One| D[Laptop]
    C -->|Two| E[iPhone]
    C -->|Three| F[fa:fa-car Car]
    D & E & F --> G((Done))
    G -.-> A
```

```mermaid
flowchart LR
    subgraph client [Client]
        ui[Web page] --> cache[(Cache)]
    end
    subgraph server [Server]
        direction TB
        api[[API]] --> auth{{Auth}}
        api --> db[(Database)]
        auth --> db
    end
    ui ==> api
    cache -. misses .-> api
    db --> report[/Report/]
    classDef hot fill:#f96,stroke:#333
    class db hot
```

```mermaid
graph TB
    a1-->b2
    subgraph one
    a1-->a2
    a2-->a3
    end
    subgraph two
    b1-->b2
    b2 --> b2
    end
    subgraph three
    c1-->c2
    end
    one --> two
    three --> two
    two --> c2
    a3 --> c1
```

```mermaid
stateDiagram-v2
    [*] --> Still
    Still --> [*]
    Still --> Moving : pushed
    Moving --> Still : friction
    Moving --> Crash
    Crash --> [*]
    state Moving {
        [*] --> Slow
        Slow --> Fast : faster
        Fast --> Slow
    }
    note right of Crash : Ouch
```

```mermaid
sequenceDiagram
    autonumber
    actor Alice
    participant J as John
    participant DB as Database
    Alice->>+J: Hello John, how are you?
    loop Healthcheck
        J->>J: Fight against hypochondria
    end
    Note right of J: Rational thoughts <br/>prevail!
    J-->>-Alice: Great!
    alt is well
        J->>DB: Save
        DB-->>J: ok
    else is sick
        J-xAlice: Not today
    end
    Note over Alice,J: A typical interaction
    J-)DB: Fire and forget
```

```mermaid
classDiagram
    direction TB
    Animal <|-- Duck
    Animal <|-- Fish
    Animal : +int age
    Animal : +String gender
    Animal: +isMammal()
    Animal: +mate()
    class Duck{
        +String beakColor
        +swim()
        +quack() bool
    }
    class Fish{
        -int sizeInFeet
        -canEat()
    }
    class Shape {
        <<interface>>
        +List~int~ points
        +draw()
    }
    Duck ..|> Shape : draws
    Duck "1" *-- "many" Egg : lays
    note for Duck "can fly"
```

```mermaid
erDiagram
    CUSTOMER ||--o{ ORDER : places
    CUSTOMER {
        string name
        string custNumber PK "Never changes"
        string sector
    }
    ORDER ||--|{ LINE-ITEM : contains
    ORDER {
        int orderNumber PK
        string deliveryAddress
    }
    LINE-ITEM }o..|| PRODUCT : of
```

```mermaid
requirementDiagram
    requirement test_req {
        id: 1
        text: the test text.
        risk: high
        verifymethod: test
    }
    element test_entity {
        type: simulation
    }
    test_entity - satisfies -> test_req
```

```mermaid
pie showData
    title Pets adopted by volunteers
    "Dogs" : 386
    "Cats" : 85
    "Rats" : 15
    "Birds" : 60
```

```mermaid
xychart-beta
    title "Sales Revenue"
    x-axis [jan, feb, mar, apr, may, jun, jul, aug, sep, oct, nov, dec]
    y-axis "Revenue (in $)" 4000 --> 11000
    bar [5000, 6000, 7500, 8200, 9500, 10500, 11000, 10200, 9200, 8500, 7000, 6000]
    line [5000, 6000, 7500, 8200, 9500, 10500, 11000, 10200, 9200, 8500, 7000, 6000]
```

```mermaid
quadrantChart
    title Reach and engagement of campaigns
    x-axis Low Reach --> High Reach
    y-axis Low Engagement --> High Engagement
    quadrant-1 We should expand
    quadrant-2 Need to promote
    quadrant-3 Re-evaluate
    quadrant-4 May be improved
    Campaign A: [0.3, 0.6]
    Campaign B: [0.45, 0.23]
    Campaign C: [0.57, 0.69]
    Campaign D: [0.78, 0.34]
```

```mermaid
radar-beta
    title Grades
    axis m["Math"], s["Science"], e["English"]
    axis h["History"], g["Geography"], a["Art"]
    curve a["Alice"]{85, 90, 80, 70, 75, 90}
    curve b["Bob"]{70, 75, 85, 80, 90, 85}
    max 100
    min 0
```

```mermaid
sankey-beta
Coal,Electricity,75
Gas,Electricity,40
Gas,Heating,55
Solar,Electricity,30
Electricity,Homes,80
Electricity,Industry,50
Electricity,Losses,15
Heating,Homes,55
```

```mermaid
gantt
    title A Gantt Diagram
    dateFormat YYYY-MM-DD
    excludes weekends
    section Section
        A task           :done, a1, 2014-01-06, 10d
        Another task     :active, after a1, 12d
    section Another
        Task in Another  :crit, 2014-01-13, 12d
        another task     :24d
        Shipped          :milestone, 2014-03-10, 0d
```

```mermaid
timeline
    title History of Social Media Platforms
    section Early
        2002 : LinkedIn
        2004 : Facebook : Google
    section Later
        2005 : YouTube
        2006 : Twitter, which has another name now
```

```mermaid
journey
    title My working day
    section Go to work
      Make tea: 5: Me
      Go upstairs: 3: Me
      Do work: 1: Me, Cat
    section Go home
      Go downstairs: 5: Me
      Sit down: 5: Me
```

```mermaid
gitGraph
    commit
    commit id: "Base"
    branch develop
    checkout develop
    commit
    commit type: HIGHLIGHT
    checkout main
    commit tag: "v1.0"
    merge develop tag: "v1.1"
    commit type: REVERSE
```

```mermaid
mindmap
  root((annie))
    Reading
      Themes
      Diagrams
        All of them
    Writing
      Tables
      Lists
    Export
      PDF
      HTML
    Files
      Search
```

```mermaid
kanban
  Todo
    [Create documentation]
    docs[Write the release notes]@{ ticket: 'AN-12', assigned: 'sam' }
  In progress
    [Draw diagrams]
  Done
    [Tables]
    [Pictures]
```

```mermaid
packet-beta
title UDP Packet
0-15: "Source Port"
16-31: "Destination Port"
32-47: "Length"
48-63: "Checksum"
64-95: "Data (variable length)"
```
