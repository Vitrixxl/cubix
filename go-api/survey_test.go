package main

import "testing"

func TestSurveyAnswers(t *testing.T) {
	body := M{"level": 18.5, "months": 24.0, "hours": 5.0, "s1": 4.1, "s2": 3.2, "s3": 2.6, "e1": 6.0, "e2": 3.0, "e3": 1.0,
		"predicted": 2.5, "confidence": 6.0, "retention": 3.1, "retentionErrors": 2.0, "transfer": 3.4, "difficulty": 3.0,
		"group": "mix", "method": "cfop", "preference": "none", "revised": false, "comment": "", "extra": "dropped"}
	answers, err := surveyAnswers(body)
	if err != nil || answers["group"] != "mix" || answers["s3"] != 2.6 || answers["extra"] != nil {
		t.Fatal(answers, err)
	}
	for key, bad := range map[string]any{"months": 2.5, "confidence": 8.0, "s1": 0.0, "group": "both", "revised": "no"} {
		broken := M{}
		for k, v := range body {
			broken[k] = v
		}
		broken[key] = bad
		if _, err := surveyAnswers(broken); err == nil {
			t.Fatal("accepted", key, bad)
		}
	}
}
